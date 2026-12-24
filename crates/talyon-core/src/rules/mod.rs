//! Automation rules. Every rule is a pure function of a `RuleContext`, returning
//! the broker commands it wants sent. The engine owns the I/O and the
//! `RuleState` bookkeeping; nothing here touches a transport.

use crate::model::*;
use crate::settings::{DailyTargetRule, SymbolRules};
use std::collections::{HashMap, HashSet};

pub mod ai_discover;
pub mod backtest_costs;
pub mod backtest_money;
pub mod backtest_parity;
pub mod backtest_robust;
pub mod backtest_sessions;
pub mod breakeven;
pub mod broker_terms;
pub mod carry;
pub mod close_in_profit;
pub mod confirm;
pub mod correlated_risk;
pub mod currency_exposure;
pub mod daily_target;
pub mod double_pattern;
pub mod drift;
pub mod dst;
pub mod entry_guards;
pub mod exits;
pub mod failed_break;
pub mod flow;
pub mod fx_convert;
pub mod h1_against;
pub mod h1_breakout;
pub mod layering;
pub mod level_cluster;
pub mod library;
pub mod library_walkforward;
pub mod live_flow;
pub mod ma_cross;
pub mod optimise;
pub mod override_limits;
pub mod packs;
pub mod pine_entry;
pub mod portfolio_overlay;
pub mod regime_guard;
pub mod reversal_guard;
pub mod session_split;
pub mod strategy;
pub mod structure_exits;
pub mod sweep;
#[cfg(feature = "mt5-native-transport")]
pub mod tick_fill;
pub mod tick_record;
pub mod ticks;
pub mod trailing;
pub mod vol_model;
pub mod watch;

pub use breakeven::breakeven;
pub use daily_target::{DailyTarget, daily_target};
pub use layering::layering;
pub use trailing::trailing;

#[derive(Debug, Default, Clone)]
pub struct RuleState {
    /// Positions whose breakeven has already fired.
    pub be_done: HashSet<i64>,
    /// Explicit per-position breakeven schedules, restored from account-bound storage.
    pub breakeven_overrides: HashMap<i64, crate::settings::BreakevenRule>,
    /// Positions the user has switched trailing off for.
    pub trailing_off: HashSet<i64>,
    /// Per-trade trailing set from a position's manage panel, restored from
    /// account-bound storage. It replaces every other trail for that ticket.
    pub trailing_overrides: HashMap<i64, trailing::TrailingRecord>,
    /// Positions from a channel whose brand does not allow trailing.
    pub trailing_locked: HashSet<i64>,
    /// Strategy positions the hourly-close-against exit watches.
    pub h1_watch: HashMap<i64, h1_against::Watch>,
    /// `h1_watch` was read back from storage since the engine started.
    pub h1_watch_loaded: bool,
    /// Positions that already had layers placed. Kept in the ledger per
    /// account (`layered:<login>:<server>`): held in memory only, every
    /// restart gave a root a second set of layers (22 Nov review).
    pub layered: HashSet<i64>,
    /// The account `layered` was read back for since the engine started.
    pub layered_for: Option<(i64, String)>,
    /// Root positions' original risk in price (|entry - placed stop|), for
    /// "add with the trade" layering. Recorded the first time a position is
    /// seen with a protective stop; in memory only, so after a restart a root
    /// whose stop has moved gets no further adds.
    pub layer_risk: HashMap<i64, f64>,
    /// Pending layer order → when its root was first seen missing (ms). See
    /// `layering::ORPHAN_LAYER_GRACE_MS`.
    pub layer_orphans: HashMap<i64, i64>,
    /// Tickets of open signal baskets. The channel's own plan places their
    /// layers, so the account's layering never treats a signal leg as a
    /// root of its own (22 Nov review: each leg got its own adds).
    pub signal_tickets: HashSet<i64>,
    /// Command key → (retry-not-before ms, attempt count).
    pub backoff: HashMap<String, (i64, u32)>,
    /// Strategy id → the bar time it last entered on, per (symbol, timeframe).
    pub strategy_last_entry: HashMap<(String, String, String), i64>,
    /// Strategy id → why it last declined to enter, for the app to show.
    pub strategy_blocked: HashMap<String, String>,
    /// Setups Alert-mode strategies found, newest last (a few dozen at most).
    pub strategy_alerts: Vec<strategy::StrategyAlert>,
    /// Strategy exit plans per open ticket (`exits`), restored from storage.
    pub exit_records: HashMap<i64, exits::ExitRecord>,
    /// `exit_records` was read back from storage since the engine started.
    pub exit_records_loaded: bool,
    /// (strategy tag, symbol) -> the ATR its last planned trade used, so the
    /// exit plan trails by the ATR the trade was planned with.
    pub strategy_plan_atr: HashMap<(String, String), f64>,
    /// Per-trade Smart Reversal Protection overrides, restored from storage.
    pub reversal_overrides: HashMap<i64, reversal_guard::ReversalRecord>,
    /// `reversal_overrides` was loaded from storage since engine startup.
    pub reversal_overrides_loaded: bool,
    /// Ticket -> unix timestamp (s) of the last closed candle that fired a reversal alert/action.
    pub reversal_fired: HashMap<i64, i64>,
    /// Ticket -> unix timestamp (s) of the last closed candle evaluated by AI Dynamic Exit.
    pub ai_exit_fired: HashMap<i64, i64>,
    /// Tickets on which AI Dynamic Exit has already taken a partial close.
    pub ai_exit_partial_done: HashSet<i64>,
    /// Real spreads per symbol by hour of day, for strategies' spread guard
    /// (sampled once a minute from live quotes; saved in the ledger under
    /// [`SPREADS_KEY`] so a restart keeps them).
    pub spread_profiles: HashMap<String, entry_guards::SpreadProfile>,
    /// The broker's live swap, one figure per symbol per day, for carry backtests.
    pub swap_history: carry::SwapHistory,
    /// The minute each symbol's spread was last sampled.
    pub spread_sampled_min: HashMap<String, i64>,
    /// When the spread profiles were last saved (unix ms), and whether a
    /// sample came in since.
    pub spreads_saved_ms: i64,
    pub spreads_unsaved: bool,
}

/// Ledger key of the live spread profiles.
pub const SPREADS_KEY: &str = "spread_profiles";
/// Least time between two saves of the spread profiles.
pub const SPREADS_SAVE_MS: i64 = 10 * 60_000;

impl RuleState {
    /// Keeps a live spread for `symbol`, at most one sample a minute.
    pub fn observe_spread(&mut self, symbol: &str, utc_seconds: i64, spread: f64) {
        let minute = utc_seconds.div_euclid(60);
        if self.spread_sampled_min.get(symbol) == Some(&minute) {
            return;
        }
        self.spread_sampled_min.insert(symbol.to_string(), minute);
        self.spread_profiles
            .entry(symbol.to_string())
            .or_default()
            .record(utc_seconds, spread);
        self.spreads_unsaved = true;
    }

    /// The spread profiles as saved JSON, when a sample came in since the last
    /// save and that save is at least SPREADS_SAVE_MS old.
    pub fn spreads_to_save(&mut self, now_ms: i64) -> Option<String> {
        if !self.spreads_unsaved || now_ms - self.spreads_saved_ms < SPREADS_SAVE_MS {
            return None;
        }
        self.spreads_unsaved = false;
        self.spreads_saved_ms = now_ms;
        serde_json::to_string(&self.spread_profiles).ok()
    }

    /// Puts back the spread profiles saved by [`Self::spreads_to_save`]; a
    /// broken entry is dropped, never guessed.
    pub fn load_spreads(&mut self, raw: &str, now_ms: i64) {
        let saved: HashMap<String, entry_guards::SpreadProfile> =
            serde_json::from_str(raw).unwrap_or_default();
        self.spread_profiles = saved
            .into_iter()
            .filter_map(|(k, p)| p.checked().map(|p| (k, p)))
            .collect();
        self.spreads_saved_ms = now_ms;
    }

    /// Record which pending layer orders have lost their root and return the
    /// ones missing their root for at least the grace period: those are to be
    /// cancelled. An order whose root is back (or that is gone) is forgotten.
    pub fn due_orphan_layers(&mut self, orphans: &[(i64, i64)], now: i64) -> Vec<i64> {
        let current: HashSet<i64> = orphans.iter().map(|(o, _)| *o).collect();
        self.layer_orphans.retain(|o, _| current.contains(o));
        let mut due = Vec::new();
        for (order, _) in orphans {
            let first = *self.layer_orphans.entry(*order).or_insert(now);
            if now - first >= layering::ORPHAN_LAYER_GRACE_MS {
                due.push(*order);
            }
        }
        due.sort_unstable();
        due
    }

    /// Forget bookkeeping for positions the broker no longer has.
    pub fn prune(&mut self, open: &[Position]) {
        let live: HashSet<i64> = open.iter().map(|p| p.ticket).collect();
        self.be_done.retain(|t| live.contains(t));
        self.breakeven_overrides.retain(|t, _| live.contains(t));
        self.trailing_off.retain(|t| live.contains(t));
        self.trailing_overrides.retain(|t, _| live.contains(t));
        self.trailing_locked.retain(|t| live.contains(t));
        self.layered.retain(|t| live.contains(t));
        self.layer_risk.retain(|t, _| live.contains(t));
        self.reversal_overrides.retain(|t, _| live.contains(t));
        self.reversal_fired.retain(|t, _| live.contains(t));
        self.ai_exit_fired.retain(|t, _| live.contains(t));
        self.ai_exit_partial_done.retain(|t| live.contains(t));
    }

    pub fn allowed(&self, key: &str, now_ms: i64) -> bool {
        self.backoff
            .get(key)
            .map(|(until, _)| now_ms >= *until)
            .unwrap_or(true)
    }

    /// Exponential backoff 1 s → 60 s after a rejection.
    pub fn note_rejection(&mut self, key: &str, now_ms: i64) {
        let attempts = self.backoff.get(key).map(|(_, n)| *n).unwrap_or(0) + 1;
        let delay = (1000i64 << (attempts - 1).min(6)).min(60_000);
        self.backoff
            .insert(key.to_string(), (now_ms + delay, attempts));
    }

    pub fn note_success(&mut self, key: &str) {
        self.backoff.remove(key);
    }
}

pub struct RuleContext<'a> {
    pub spec: &'a SymbolSpec,
    pub rules: &'a SymbolRules,
    pub tick: &'a Tick,
    pub positions: &'a [Position],
    pub orders: &'a [Order],
    /// Support/resistance prices for the symbol (any order), used by layering.
    pub levels: &'a [f64],
    pub state: &'a RuleState,
    /// The engine's daily-target verdict for this tick, when the rule is on.
    pub daily: Option<&'a DailyTarget>,
    pub daily_rule: DailyTargetRule,
}

/// Current price a stop would be measured against for this position.
pub fn exit_price(pos: &Position, tick: &Tick) -> f64 {
    match pos.side {
        Side::Buy => tick.bid,
        Side::Sell => tick.ask,
    }
}

pub fn pips_in_profit(spec: &SymbolSpec, pos: &Position, tick: &Tick) -> f64 {
    (exit_price(pos, tick) - pos.price_open) * pos.side.sign() / spec.pip_size()
}

pub fn cash_in_profit(spec: &SymbolSpec, pos: &Position, tick: &Tick) -> f64 {
    pips_in_profit(spec, pos, tick) * spec.pip_value(pos.volume)
}

/// True when a proposed stop is far enough from the current price to satisfy
/// the broker's stops level.
pub fn stop_allowed(spec: &SymbolSpec, pos: &Position, tick: &Tick, sl: f64) -> bool {
    let px = exit_price(pos, tick);
    let min = spec.min_stop_distance();
    match pos.side {
        Side::Buy => sl <= px - min,
        Side::Sell => sl >= px + min,
    }
}

/// Run every enabled rule for one symbol. Only positions of `ctx.tick.symbol`
/// are considered.
pub fn evaluate(ctx: &RuleContext) -> Vec<BrokerCommand> {
    let mut out = Vec::new();
    out.extend(breakeven(ctx));
    out.extend(trailing(ctx));
    out.extend(daily_target(ctx));
    out.extend(layering(ctx));
    // A position gets at most one modify per pass, and it is whichever of the
    // rules that fired locks the most in — resolved by price rather than by
    // order, so a rule added later cannot quietly loosen a stop.
    let side: HashMap<i64, Side> = ctx.positions.iter().map(|p| (p.ticket, p.side)).collect();
    let mut best: HashMap<i64, f64> = HashMap::new();
    for c in &out {
        if let BrokerCommand::ModifyPosition { ticket, sl, .. } = c {
            let Some(s) = side.get(ticket) else { continue };
            let merged = best
                .get(ticket)
                .map_or(*sl, |cur| daily_target::tighter(*s, *cur, *sl));
            best.insert(*ticket, merged);
        }
    }
    let mut seen = HashSet::new();
    out.retain_mut(|c| match c {
        BrokerCommand::ModifyPosition { ticket, sl, .. } => {
            if !seen.insert(*ticket) {
                return false;
            }
            if let Some(v) = best.get(ticket) {
                *sl = *v;
            }
            true
        }
        _ => true,
    });
    out
}

#[cfg(test)]
pub(crate) mod testutil {
    use super::*;

    pub fn pos(ticket: i64, side: Side, open: f64, sl: f64, tp: f64, volume: f64) -> Position {
        Position {
            ticket,
            symbol: "XAUUSD".into(),
            side,
            volume,
            price_open: open,
            sl,
            tp,
            ..Default::default()
        }
    }

    pub fn tick(bid: f64) -> Tick {
        Tick {
            symbol: "XAUUSD".into(),
            time_ms: 1_000,
            bid,
            ask: bid + 0.2,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::*;
    use super::*;

    #[test]
    fn profit_helpers_use_exit_side() {
        let spec = SymbolSpec::xauusd();
        let long = pos(1, Side::Buy, 2000.0, 0.0, 0.0, 0.1);
        let t = tick(2001.0);
        assert!((pips_in_profit(&spec, &long, &t) - 10.0).abs() < 1e-9);
        assert!((cash_in_profit(&spec, &long, &t) - 10.0).abs() < 1e-9); // 10 pips * 1.0/pip at 0.1 lot
        let short = pos(2, Side::Sell, 2000.0, 0.0, 0.0, 0.1);
        // ask = 2001.2 → -12 pips
        assert!((pips_in_profit(&spec, &short, &t) + 12.0).abs() < 1e-9);
    }

    #[test]
    fn backoff_grows_and_clears() {
        let mut s = RuleState::default();
        assert!(s.allowed("k", 0));
        s.note_rejection("k", 0);
        assert!(!s.allowed("k", 500));
        assert!(s.allowed("k", 1000));
        s.note_rejection("k", 1000);
        assert!(!s.allowed("k", 2500));
        assert!(s.allowed("k", 3000));
        for _ in 0..10 {
            s.note_rejection("k", 0);
        }
        assert_eq!(s.backoff["k"].0, 60_000);
        s.note_success("k");
        assert!(s.allowed("k", 0));
    }
}
