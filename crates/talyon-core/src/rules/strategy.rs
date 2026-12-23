//! Native closed-candle entries. Entry risk is enforced by Engine::mutate_inner.
use crate::markup::Markup;
use crate::markup::structure::StructureKind;
use crate::model::{Bar, BrokerCommand, Deal, DealEntry, Position, Side, SymbolSpec};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Entry {
    Research {
        #[serde(default)]
        model: crate::research::setups::Model,
    },
    StructureBreak {
        #[serde(default)]
        kinds: Vec<String>,
    },
    LevelBounce {
        #[serde(default = "two")]
        min_touches: u32,
    },
    TrendLineBreak {
        #[serde(default = "half")]
        min_score: f64,
    },
    Deterministic {
        #[serde(default)]
        model: crate::deterministic::Model,
        #[serde(default)]
        small_account: crate::deterministic::SmallAccount,
    },
    /// The desk's `h1_breakout_v1`, evaluated on the closed H1 bar with the
    /// H4 trend from the same history. Parameters sit under `model` so a
    /// client that only round-trips `model` keeps them.
    H1Breakout {
        #[serde(default)]
        model: super::h1_breakout::Model,
    },
    /// A failed break of a previous day/week/month high or low: the next
    /// candle makes no new extreme and closes back inside, and the trade goes
    /// back into the range (see `super::failed_break`). With no `target` set
    /// on the strategy, the target is `aim` of that previous range.
    FailedBreak {
        #[serde(default = "super::failed_break::default_periods")]
        periods: Vec<crate::markup::periods::Period>,
        #[serde(default)]
        aim: super::failed_break::RangeTarget,
    },
    /// A reversal at a cluster of previous day/week/month lines: the candle
    /// comes into the zone and closes back out the side it came from (see
    /// `super::level_cluster`). With no `target` set, it aims at `aim`.
    LevelCluster {
        #[serde(default = "super::level_cluster::default_lines")]
        lines: Vec<String>,
        #[serde(default = "super::level_cluster::default_width_atr")]
        width_atr: f64,
        #[serde(default = "super::level_cluster::default_min_lines")]
        min_lines: u32,
        #[serde(default)]
        aim: super::level_cluster::ClusterTarget,
    },
    /// VWAP from the start of the broker day or week (see `super::flow`):
    /// a pullback to it (or to a band on its own side) that holds, or a
    /// stretch to a band that turns back, aiming at VWAP.
    Vwap {
        #[serde(default)]
        anchor: super::flow::VwapAnchor,
        #[serde(default)]
        band: f64,
        #[serde(default)]
        mode: super::flow::VwapMode,
    },
    /// Price comes back into an order block (the last opposite candle before
    /// a break of structure) and closes its way. The stop goes beyond it.
    OrderBlock {
        #[serde(default = "super::flow::d_pivot")]
        pivot: usize,
        #[serde(default = "super::flow::d_max_age")]
        max_age: u32,
        #[serde(default = "super::flow::d_fresh")]
        fresh: bool,
    },
    /// The M (double top, sells) and W (double bottom, buys): in at the second
    /// top, on the break of the middle line, or on its retest (see `super::double_pattern`).
    DoublePattern {
        #[serde(default)]
        way: super::double_pattern::Way,
        #[serde(default = "super::double_pattern::d_tolerance")]
        tolerance_atr: f64,
        #[serde(default = "super::double_pattern::d_depth")]
        depth_atr: f64,
        #[serde(default = "super::double_pattern::d_lookback")]
        lookback: u32,
        #[serde(default = "super::double_pattern::d_pivot")]
        pivot: usize,
    },
    /// Moving averages cross on the strategy's own closed candles: buy when
    /// the fast average crosses above the slow one, sell when it crosses
    /// below; `buy`/`sell` switch a side off (see `super::ma_cross`).
    MaCross {
        #[serde(default = "super::ma_cross::d_fast")]
        fast: u32,
        #[serde(default)]
        fast_ma: super::ma_cross::Average,
        #[serde(default = "super::ma_cross::d_slow")]
        slow: u32,
        #[serde(default)]
        slow_ma: super::ma_cross::Average,
        #[serde(default = "super::ma_cross::yes")]
        buy: bool,
        #[serde(default = "super::ma_cross::yes")]
        sell: bool,
    },
    /// Custom Pine Script v4/v5/v6 `strategy(...)` evaluated bar-by-bar through
    /// `gd-pine` on closed candles (see `super::pine_entry`).
    Pine {
        source: String,
        #[serde(default)]
        inputs: std::collections::BTreeMap<String, serde_json::Value>,
    },
    /// Multi-symbol Smart Money Technique (SMT) divergence against a correlated
    /// `peer` symbol (for example `EURUSD` vs `USDJPY` with `inverted: true`, or
    /// `EURUSD` vs `GBPUSD`). Evaluated on aligned closed candles.
    Smt {
        peer: String,
        #[serde(default)]
        inverted: bool,
        #[serde(default = "d_smt_lookback")]
        lookback: usize,
        #[serde(default = "d_yes")]
        require_full_engulfing: bool,
        #[serde(default = "d_yes")]
        two_swing_stop: bool,
        #[serde(default = "d_yes")]
        require_htf_irl: bool,
    },
}
fn two() -> u32 {
    2
}
fn half() -> f64 {
    0.5
}
fn d_smt_lookback() -> usize {
    20
}
fn d_yes() -> bool {
    true
}
impl Default for Entry {
    fn default() -> Self {
        Entry::StructureBreak {
            kinds: vec!["bos".into(), "choch".into()],
        }
    }
}
use super::structure_exits::{self as sx, LevelKind};
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum StopMode {
    /// Beyond the lower of the signal's anchor and the signal bar's low (a
    /// sell: the higher of anchor and high), plus `pad_atr` ATRs. For a
    /// structure break the anchor is the broken swing, so this is usually
    /// the signal bar's extreme, not a protective swing: use `swing` or
    /// `structure_break` for that. Kept as it is: it is the default.
    LastSwing {
        #[serde(default = "quarter")]
        pad_atr: f64,
    },
    Atr {
        multiple: f64,
    },
    Pips {
        pips: f64,
    },
    /// Beyond the most recent confirmed opposing swing (a swing low for a
    /// buy) on the stop's side of the entry, within `lookback` bars.
    Swing {
        #[serde(default = "sx::d_pad_atr")]
        pad_atr: f64,
        #[serde(default)]
        pad_pips: f64,
        #[serde(default = "sx::d_swing_lookback")]
        lookback: u32,
        #[serde(default = "sx::d_min_stop_atr")]
        min_stop_atr: f64,
        #[serde(default = "sx::d_max_stop_atr")]
        max_stop_atr: f64,
    },
    /// Beyond the nearest protective level of `kinds` at least
    /// `min_stop_atr` from the entry.
    Level {
        #[serde(default = "sx::default_stop_kinds")]
        kinds: Vec<LevelKind>,
        #[serde(default = "sx::d_pad_atr")]
        pad_atr: f64,
        #[serde(default)]
        pad_pips: f64,
        #[serde(default = "sx::d_min_stop_atr")]
        min_stop_atr: f64,
        #[serde(default = "sx::d_max_stop_atr")]
        max_stop_atr: f64,
    },
    /// Beyond the swing whose break would flip structure: the last swing
    /// low before the latest bullish break (a sell mirrors it).
    StructureBreak {
        #[serde(default = "sx::d_pad_atr")]
        pad_atr: f64,
        #[serde(default)]
        pad_pips: f64,
        #[serde(default = "sx::d_break_lookback")]
        lookback: u32,
        #[serde(default = "sx::d_min_stop_atr")]
        min_stop_atr: f64,
        #[serde(default = "sx::d_max_stop_atr")]
        max_stop_atr: f64,
    },
}
fn quarter() -> f64 {
    0.25
}
impl Default for StopMode {
    fn default() -> Self {
        StopMode::LastSwing { pad_atr: 0.25 }
    }
}
impl StopMode {
    /// A stop placed at market structure (`swing`, `level`, `structure_break`).
    pub fn is_structural(&self) -> bool {
        matches!(
            self,
            StopMode::Swing { .. } | StopMode::Level { .. } | StopMode::StructureBreak { .. }
        )
    }
    pub fn validate(&self) -> Result<(), String> {
        let (pads, band, lookback, kinds): (
            [f64; 2],
            (f64, f64),
            Option<u32>,
            Option<&Vec<LevelKind>>,
        ) = match self {
            StopMode::LastSwing { .. } | StopMode::Atr { .. } | StopMode::Pips { .. } => {
                return Ok(());
            }
            StopMode::Swing {
                pad_atr,
                pad_pips,
                lookback,
                min_stop_atr,
                max_stop_atr,
            } => (
                [*pad_atr, *pad_pips],
                (*min_stop_atr, *max_stop_atr),
                Some(*lookback),
                None,
            ),
            StopMode::Level {
                kinds,
                pad_atr,
                pad_pips,
                min_stop_atr,
                max_stop_atr,
            } => (
                [*pad_atr, *pad_pips],
                (*min_stop_atr, *max_stop_atr),
                None,
                Some(kinds),
            ),
            StopMode::StructureBreak {
                pad_atr,
                pad_pips,
                lookback,
                min_stop_atr,
                max_stop_atr,
            } => (
                [*pad_atr, *pad_pips],
                (*min_stop_atr, *max_stop_atr),
                Some(*lookback),
                None,
            ),
        };
        if pads.iter().any(|v| !v.is_finite() || *v < 0.0) {
            return Err("stop: pads must be finite and 0 or more".into());
        }
        if pads[0] > 5.0 {
            return Err("stop: pad_atr is at most 5".into());
        }
        let (lo, hi) = band;
        if !(lo.is_finite() && hi.is_finite() && lo >= 0.0 && hi > lo && hi <= 50.0) {
            return Err("stop: need 0 <= min_stop_atr < max_stop_atr <= 50".into());
        }
        if let Some(n) = lookback {
            if n == 0 || n > sx::MAX_LOOKBACK {
                return Err(format!("stop: lookback must be 1 to {}", sx::MAX_LOOKBACK));
            }
        }
        if kinds.is_some_and(|k| k.is_empty()) {
            return Err("stop: choose at least one kind of level".into());
        }
        Ok(())
    }
    /// The structural stop for `c`, or why there is none; `None` for the
    /// modes that are not structural.
    fn structural(&self, c: &sx::Ctx) -> Option<Result<f64, sx::Refusal>> {
        Some(match self {
            StopMode::Swing {
                pad_atr,
                pad_pips,
                lookback,
                min_stop_atr,
                max_stop_atr,
            } => sx::swing_stop(
                c,
                *pad_atr,
                *pad_pips,
                *lookback,
                *min_stop_atr,
                *max_stop_atr,
            ),
            StopMode::Level {
                kinds,
                pad_atr,
                pad_pips,
                min_stop_atr,
                max_stop_atr,
            } => sx::level_stop(c, kinds, *pad_atr, *pad_pips, *min_stop_atr, *max_stop_atr),
            StopMode::StructureBreak {
                pad_atr,
                pad_pips,
                lookback,
                min_stop_atr,
                max_stop_atr,
            } => sx::structure_break_stop(
                c,
                *pad_atr,
                *pad_pips,
                *lookback,
                *min_stop_atr,
                *max_stop_atr,
            ),
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub start_minute: u32,
    pub end_minute: u32,
    #[serde(default)]
    pub days: [bool; 7],
    /// Trading hours painted on a week grid in UK time, Monday first. Each
    /// day is a bit mask of [`UK_BLOCKS`]: bit 0 is 00-07, bit 4 is 20-24.
    /// When set it replaces the one daily window above, which runs on the
    /// broker's clock; `None` keeps that window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uk_hours: Option<[u8; 7]>,
}
impl Default for Session {
    fn default() -> Self {
        Self {
            start_minute: 0,
            end_minute: 0,
            days: [true, true, true, true, true, false, false],
            uk_hours: None,
        }
    }
}

/// The blocks of the hours grid, as [start, end) minutes of the UK day:
/// 00-07, 07-12, 12-17, 17-20 and 20-24.
pub const UK_BLOCKS: [(u32, u32); 5] = [
    (0, 420),
    (420, 720),
    (720, 1020),
    (1020, 1200),
    (1200, 1440),
];

/// The UK day (0 Monday) and grid block of a UTC moment, British Summer Time included.
pub fn uk_block(utc_seconds: i64) -> (usize, usize) {
    let (day, minute) = super::backtest_sessions::uk_local(utc_seconds);
    let block = UK_BLOCKS
        .iter()
        .position(|(a, b)| minute >= *a && minute < *b)
        .unwrap_or(UK_BLOCKS.len() - 1);
    (day, block)
}

impl Session {
    /// The hours check the engine runs before each entry. With painted UK
    /// hours it needs the UTC moment; without one it refuses, so a grid never
    /// quietly reads the broker's clock as UK time.
    pub fn allows_at(&self, server_seconds: i64, utc_seconds: Option<i64>) -> bool {
        match self.uk_hours {
            Some(mask) => utc_seconds.is_some_and(|utc| {
                let (day, block) = uk_block(utc);
                mask[day] & (1 << block) != 0
            }),
            None => self.allows(server_seconds),
        }
    }

    pub fn allows(&self, server_seconds: i64) -> bool {
        let minute = (server_seconds.rem_euclid(86_400) / 60) as u32;
        let day = ((server_seconds.div_euclid(86_400) + 3).rem_euclid(7)) as usize;
        if self.days.iter().any(|d| *d) && !self.days[day] {
            return false;
        }
        if self.start_minute == self.end_minute {
            return true;
        }
        if self.start_minute < self.end_minute {
            minute >= self.start_minute && minute < self.end_minute
        } else {
            minute >= self.start_minute || minute < self.end_minute
        }
    }
}

/// No strategy trade goes out without a target. One saved before that rule, or
/// one whose entry named no price, aims this many times its risk away.
pub const FALLBACK_TARGET_R: f64 = 6.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Strategy {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub symbols: Vec<String>,
    pub timeframe: String,
    pub entry: Entry,
    pub with_bias_only: bool,
    /// Target risk, not an instruction to distort a stop to fit a minimum lot.
    pub risk_pct: f64,
    pub stop: StopMode,
    pub tp_r: f64,
    pub session: Session,
    pub max_positions: u32,
    pub cooldown_bars: u32,
    pub daily_loss_stop: f64,
    /// The strategy's latest walk-forward result, written by the backtest. The
    /// admission gate reads it to decide whether this may auto-trade; `None`
    /// means unproven.
    #[serde(default)]
    pub evidence: Option<crate::research::evidence::WalkForwardEvidence>,
    /// "Close when the hourly trend turns against the trade": the live desk's
    /// `h1_against` exit (see `super::h1_against`). `None` is the preset's
    /// own default, which is on for the BTC breakout as the desk runs it.
    #[serde(default)]
    pub exit_h1_against: Option<bool>,
    /// Alert only: when the setup appears the phone is told, with a one-tap
    /// "Place this trade", and nothing is placed by itself. Only read while
    /// `enabled` (see [`Strategy::mode`]).
    #[serde(default)]
    pub alert: bool,
    /// This strategy's own exit plan in R (breakeven, trail, a target capped
    /// at a day/week/month level). `None`, the default, leaves its trades to
    /// the house breakeven and trailing exactly as before; `Some` means the
    /// strategy owns its management and the house rules leave it alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exits: Option<super::exits::StrategyExits>,
    /// Checks the signal bar must all pass (empty: none, as before).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub confirmations: Vec<super::confirm::Confirmation>,
    /// More entry triggers besides `entry`, joined by `combine`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<Entry>,
    /// All: every trigger (`entry` and each of `also`) fired the same way
    /// within the last `within_bars` closed bars, one of them on this bar.
    /// Any: any one fires on this bar.
    #[serde(default, skip_serializing_if = "Combine::is_all")]
    pub combine: Combine,
    /// For All: how many closed bars, this one included, the triggers may
    /// spread over. 0 and 1 both mean this bar only.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub within_bars: u32,
    /// Where the target goes. `None` (the default, and every older file) is
    /// `tp_r` times the stop distance; `next_level` puts it just short of
    /// the next level price is likely to reach.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<sx::TargetMode>,
    /// Whose Trade management runs this strategy's trades once filled: its
    /// own plan (`exits`: breakeven, trail, adds, partials), the default, or
    /// the account's per-symbol Trade management. Under the account's the
    /// strategy's own plan is kept but not used; never both at once.
    #[serde(default, skip_serializing_if = "Management::is_own")]
    pub management: Management,
    /// The id of the strategy this is a session copy of ("Split by
    /// session", B2): the apps list it under that one, and the backtest runs
    /// the copies together on one account. Empty for any other strategy.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub split_from: String,
    /// Auto-pause regime guard: step down from Auto → Alert after this many
    /// consecutive losing closed trades. 0 = off.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub auto_pause_losses: u32,
    /// Auto-pause regime guard: step down from Auto → Alert once rolling
    /// drawdown across recent closed trades reaches this many R. 0 = off.
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub auto_pause_drawdown_r: f64,
    /// Volatility-regime filter (minimum rolling ATR percentile, 0..=100; 0 = off).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub min_atr_percentile: f64,
    /// Volatility-regime filter (maximum rolling ATR percentile, 0..=100; 0 = off).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub max_atr_percentile: f64,
    /// Drawdown-scaled risk throttle: when rolling strategy drawdown reaches this many R,
    /// scale position risk % by `drawdown_throttle_mult` (0 = off).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub drawdown_throttle_r: f64,
    /// Risk multiplier applied while in drawdown throttle (e.g. 0.5 = half risk).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub drawdown_throttle_mult: f64,
    /// Per-strategy high-impact news pause opt-in flag.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pause_on_news: bool,
    /// Optional per-strategy Smart Reversal Protection rule (overrides account default
    /// for trades opened by this strategy; still overridable per open ticket).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reversal_guard: Option<super::reversal_guard::ReversalGuardRule>,
    /// Spread guard: skip an entry while the spread is above this many times
    /// the median spread seen at that hour of the day (0 = off).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub spread_guard_k: f64,
    /// Rollover guard: no entries 16:55-17:10 New York time (off by default).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rollover_guard: bool,
    /// Weekend guard: no entries in the first this-many minutes after the
    /// market reopens from a weekend or holiday (0 = off). Also the window
    /// of the gap guard.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub open_guard_minutes: u32,
    /// Gap guard: no entries soon after a reopening gap wider than this many
    /// ATRs (within `open_guard_minutes`, or 60 minutes when that is 0; 0 = off).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub gap_guard_atr: f64,
    /// Volatility targeting: size lots so the position's annualised
    /// volatility is this % of equity, from the market's realised volatility
    /// (0 = off: lots from `risk_pct` as before).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub vol_target_pct: f64,
    /// Leverage cap on one entry: notional at most this many times equity (0 = off).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub vol_max_leverage: f64,
    /// Tick-spike guard: skip an entry while the last half hour of ticks is
    /// moving more than this many times the candles' volatility (0 = off).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub tick_vol_guard_k: f64,
}

fn is_zero_f64(v: &f64) -> bool {
    *v <= 0.0
}

/// See [`Strategy::management`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Management {
    #[default]
    Own,
    Account,
}
impl Management {
    pub fn is_own(&self) -> bool {
        *self == Management::Own
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Combine {
    #[default]
    All,
    Any,
}
impl Combine {
    pub fn is_all(&self) -> bool {
        *self == Combine::All
    }
}
fn is_zero(v: &u32) -> bool {
    *v == 0
}
/// Most extra triggers and the widest window a strategy may combine.
pub const MAX_ALSO: usize = 4;
pub const MAX_WITHIN_BARS: u32 = 50;

/// What a strategy does when its setup appears, chosen per strategy on the
/// phone. Stored as `enabled` + `alert` so older apps and settings files read
/// the same strategies as before (an older file has no `alert`: Auto or Off).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunMode {
    /// Not watched.
    Off,
    /// Watched; the phone is told and the owner places it with one tap.
    Alert,
    /// Watched and placed by the engine itself.
    Auto,
}
impl Default for Strategy {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "New strategy".into(),
            enabled: false,
            symbols: Vec::new(),
            timeframe: "M15".into(),
            entry: Entry::default(),
            with_bias_only: true,
            risk_pct: 0.5,
            stop: StopMode::default(),
            tp_r: 2.0,
            session: Session::default(),
            max_positions: 1,
            cooldown_bars: 3,
            daily_loss_stop: 0.0,
            evidence: None,
            exit_h1_against: None,
            alert: false,
            exits: None,
            confirmations: Vec::new(),
            also: Vec::new(),
            combine: Combine::All,
            within_bars: 0,
            target: None,
            management: Management::Own,
            split_from: String::new(),
            auto_pause_losses: 0,
            auto_pause_drawdown_r: 0.0,
            min_atr_percentile: 0.0,
            max_atr_percentile: 0.0,
            drawdown_throttle_r: 0.0,
            drawdown_throttle_mult: 0.0,
            pause_on_news: false,
            reversal_guard: None,
            spread_guard_k: 0.0,
            rollover_guard: false,
            open_guard_minutes: 0,
            gap_guard_atr: 0.0,
            vol_target_pct: 0.0,
            tick_vol_guard_k: 0.0,
            vol_max_leverage: 0.0,
        }
    }
}
impl Strategy {
    pub fn mode(&self) -> RunMode {
        match (self.enabled, self.alert) {
            (false, _) => RunMode::Off,
            (true, true) => RunMode::Alert,
            (true, false) => RunMode::Auto,
        }
    }
    pub fn set_mode(&mut self, mode: RunMode) {
        self.enabled = mode != RunMode::Off;
        self.alert = mode == RunMode::Alert;
    }
    /// Whether the hourly-close-against exit is on for this strategy.
    /// Off by default when the stop or target is at structure: a trusted
    /// exit is not closed early unless the owner turns this on.
    pub fn h1_against_exit(&self) -> bool {
        self.exit_h1_against.unwrap_or(
            self.id == super::h1_breakout::BTC_ID
                && matches!(self.entry, Entry::H1Breakout { .. })
                && !self.structure_exits(),
        )
    }
    /// The stop or the target is placed at market structure.
    pub fn structure_exits(&self) -> bool {
        self.stop.is_structural() || matches!(self.target, Some(sx::TargetMode::NextLevel { .. }))
    }
    pub fn trades(&self, symbol: &str) -> bool {
        self.symbols.is_empty() || self.symbols.iter().any(|s| s.eq_ignore_ascii_case(symbol))
    }
    pub fn tag(&self) -> String {
        format!("st:{}", self.id)
    }
    /// Strategies whose broker SL/TP are the plan: house breakeven, trailing
    /// and layering would change what was replayed, so they stay off these.
    /// A strategy with its own exit plan (`exits`) owns its management too,
    /// and so does one whose stop or target is at structure: that exit is
    /// trusted, and only an `exits` plan the owner sets moves it.
    ///
    /// A strategy set to the account's Trade management (or every strategy,
    /// when the account's "Use for all strategies" is on) owns nothing: the
    /// house rules run its trades. See [`Strategy::owns_management_under`].
    pub fn owns_management(&self) -> bool {
        self.owns_management_under(false)
    }
    /// [`Strategy::owns_management`], with the account's "Use the account's
    /// Trade management for all strategies" switch (`account_for_all`).
    pub fn owns_management_under(&self, account_for_all: bool) -> bool {
        !self.account_managed(account_for_all)
            && (matches!(
                self.entry,
                Entry::Deterministic { .. } | Entry::H1Breakout { .. }
            ) || self.exits.is_some()
                || self.structure_exits())
    }
    /// The account's Trade management runs this strategy's trades: its own
    /// choice, or every strategy's when `account_for_all` is on.
    pub fn account_managed(&self, account_for_all: bool) -> bool {
        account_for_all || self.management == Management::Account
    }
    /// The strategy's own after-fill plan, unless the account's Trade
    /// management runs its trades (then it is kept but not used).
    pub fn own_exits(&self, account_for_all: bool) -> Option<&super::exits::StrategyExits> {
        self.exits
            .as_ref()
            .filter(|_| !self.account_managed(account_for_all))
    }
    /// Checks of the parts every strategy kind shares (its exit plan).
    pub fn validate_plan(&self) -> Result<(), String> {
        let named = |why: String| format!("{}: {why}", self.id);
        if let Some(e) = &self.exits {
            e.validate().map_err(named)?;
        }
        if let Some(rg) = &self.reversal_guard {
            rg.validate().map_err(named)?;
        }
        self.stop.validate().map_err(named)?;
        if let Some(t) = &self.target {
            t.validate().map_err(named)?;
        }
        if matches!(self.entry, Entry::Deterministic { .. })
            && (self.stop.is_structural() || self.target.is_some())
        {
            return Err(named(
                "a deterministic model sets its own stop and target".into(),
            ));
        }
        if matches!(self.target, Some(sx::TargetMode::NextLevel { .. }))
            && self.exits.as_ref().is_some_and(|e| e.target_at_level)
        {
            return Err(named(
                "target next_level already stops at a level: turn off exits.target_at_level".into(),
            ));
        }
        if let Entry::FailedBreak { periods, .. } = &self.entry {
            if periods.is_empty() {
                return Err(named("failed break: choose the day, week or month".into()));
            }
            if self.target.is_none() && self.exits.as_ref().is_some_and(|e| e.target_at_level) {
                return Err(named("a failed break already aims at a level of the range: turn off exits.target_at_level".into()));
            }
        }
        if self
            .also
            .iter()
            .any(|e| matches!(e, Entry::FailedBreak { .. }))
        {
            return Err(named(
                "also: a failed break can only be the main entry".into(),
            ));
        }
        if let Entry::LevelCluster {
            lines,
            width_atr,
            min_lines,
            ..
        } = &self.entry
        {
            super::level_cluster::validate(lines, *width_atr, *min_lines).map_err(named)?;
            if self.target.is_none() && self.exits.as_ref().is_some_and(|e| e.target_at_level) {
                return Err(named("a level cluster reversal already aims at the next cluster: turn off exits.target_at_level".into()));
            }
        }
        if self
            .also
            .iter()
            .any(|e| matches!(e, Entry::LevelCluster { .. }))
        {
            return Err(named(
                "also: a level cluster reversal can only be the main entry".into(),
            ));
        }
        for e in std::iter::once(&self.entry).chain(self.also.iter()) {
            match e {
                Entry::Vwap { band, mode, .. } => {
                    super::flow::validate_vwap(*band, *mode).map_err(named)?
                }
                Entry::OrderBlock { pivot, max_age, .. } => {
                    super::flow::validate_block(*pivot, *max_age).map_err(named)?
                }
                Entry::DoublePattern {
                    tolerance_atr,
                    depth_atr,
                    lookback,
                    pivot,
                    ..
                } => super::double_pattern::validate(*tolerance_atr, *depth_atr, *lookback, *pivot)
                    .map_err(named)?,
                Entry::MaCross {
                    fast,
                    slow,
                    buy,
                    sell,
                    ..
                } => super::ma_cross::validate(*fast, *slow, *buy, *sell).map_err(named)?,
                Entry::Pine { source, .. } => super::pine_entry::validate(source).map_err(named)?,
                Entry::Smt { peer, lookback, .. } => {
                    let p = peer.trim();
                    if p.is_empty()
                        || p.len() > 32
                        || !p.bytes().all(|b| {
                            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/')
                        })
                    {
                        return Err(named(
                            "smt: choose a valid correlated peer symbol (e.g. USDJPY or GBPUSD)"
                                .into(),
                        ));
                    }
                    if !(5..=200).contains(lookback) {
                        return Err(named("smt: lookback must be 5 to 200 candles".into()));
                    }
                }
                _ => {}
            }
        }
        self.guards_problem().map_err(named)?;
        for e in std::iter::once(&self.entry).chain(self.also.iter()) {
            if let Entry::Research { model } = e {
                self.daily_index_problem(model).map_err(named)?;
                self.carry_problem(model).map_err(named)?;
            }
        }
        if self.also.len() > MAX_ALSO {
            return Err(named(format!("also: at most {MAX_ALSO} more triggers")));
        }
        if self.within_bars > MAX_WITHIN_BARS {
            return Err(named(format!("within_bars: at most {MAX_WITHIN_BARS}")));
        }
        for e in &self.also {
            match e {
                Entry::Deterministic { .. } => {
                    return Err(named(
                        "also: a deterministic model can only be the main entry".into(),
                    ));
                }
                Entry::Research { model } => model.validate().map_err(named)?,
                Entry::H1Breakout { model } => model.validate().map_err(named)?,
                _ => {}
            }
        }
        if self.confirmations.len() > 10 {
            return Err(named("confirmations: at most 10".into()));
        }
        if let Some(tf) = crate::candles::Timeframe::parse(&self.timeframe) {
            for c in &self.confirmations {
                c.validate(tf).map_err(named)?;
            }
        } else if !self.confirmations.is_empty() {
            return Err(named("confirmations need a valid timeframe".into()));
        }
        Ok(())
    }
    /// The entry guards and volatility sizing take a range each (0 = off).
    fn guards_problem(&self) -> Result<(), String> {
        let within =
            |v: f64, lo: f64, hi: f64| v.is_finite() && (v == 0.0 || (lo..=hi).contains(&v));
        if !within(self.spread_guard_k, 1.0, 20.0) {
            return Err("spread_guard_k: 0 (off) or 1 to 20 times the usual spread".into());
        }
        if self.open_guard_minutes > 1440 {
            return Err("open_guard_minutes: at most 1440".into());
        }
        if !within(self.gap_guard_atr, 0.1, 20.0) {
            return Err("gap_guard_atr: 0 (off) or 0.1 to 20 ATR".into());
        }
        if !within(self.vol_target_pct, 0.1, 100.0) {
            return Err("vol_target_pct: 0 (off) or 0.1 to 100".into());
        }
        if !within(self.vol_max_leverage, 0.1, 100.0) {
            return Err("vol_max_leverage: 0 (off) or 0.1 to 100".into());
        }
        if !within(self.tick_vol_guard_k, 1.0, 20.0) {
            return Err("tick_vol_guard_k: 0 (off) or 1 to 20 times the usual volatility".into());
        }
        Ok(())
    }
    /// Carry holds for nights: daily or four-hour candles, named markets,
    /// and a trend long enough to mean something.
    fn carry_problem(&self, model: &crate::research::setups::Model) -> Result<(), String> {
        use crate::research::setups::Setup;
        if model.setup != Setup::Carry {
            return Ok(());
        }
        if self.timeframe != "D1" && self.timeframe != "H4" {
            return Err("carry runs on daily (D1) or four-hour (H4) candles only".into());
        }
        if self.symbols.is_empty() {
            return Err("carry needs the markets it trades named".into());
        }
        if model.slow < 20 {
            return Err("carry needs a slow average of at least 20 candles".into());
        }
        if model.long_only {
            return Err("carry takes whichever side the swap pays: clear long_only".into());
        }
        Ok(())
    }
    /// The turn of the month and IBS reversion were proven only on daily
    /// index candles, buying: anything else is refused, never guessed.
    fn daily_index_problem(&self, model: &crate::research::setups::Model) -> Result<(), String> {
        use crate::research::setups::Setup;
        if !matches!(model.setup, Setup::TurnOfMonth | Setup::IbsReversion) {
            return Ok(());
        }
        if self.timeframe != "D1" {
            return Err("this setup runs on daily (D1) candles only".into());
        }
        if !model.long_only {
            return Err("this setup buys only: set long_only".into());
        }
        if self.symbols.is_empty()
            || self
                .symbols
                .iter()
                .any(|s| crate::model::index_symbol(s).is_none())
        {
            return Err("this setup trades the index markets only (SP500, NAS100, GER40)".into());
        }
        Ok(())
    }
    /// Closed bars of its own timeframe a decision needs.
    pub fn bars_needed(&self) -> usize {
        let mut n = crate::engine::STRATEGY_BARS;
        if std::iter::once(&self.entry)
            .chain(self.also.iter())
            .any(|e| matches!(e, Entry::H1Breakout { .. }))
        {
            n = n.max(super::h1_breakout::H1_BARS_NEEDED);
        }
        for e in std::iter::once(&self.entry).chain(self.also.iter()) {
            match e {
                Entry::MaCross {
                    fast,
                    fast_ma,
                    slow,
                    slow_ma,
                    ..
                } => {
                    n = n.max(super::ma_cross::bars_needed(
                        *fast_ma, *fast, *slow_ma, *slow,
                    ));
                }
                Entry::Pine { .. } => {
                    n = n.max(super::pine_entry::bars_needed());
                }
                Entry::Smt {
                    lookback,
                    require_htf_irl,
                    ..
                } => {
                    let min_smt = if *require_htf_irl { 260 } else { lookback + 40 };
                    n = n.max(min_smt);
                }
                _ => {}
            }
        }
        if let Some(tf) = crate::candles::Timeframe::parse(&self.timeframe) {
            for c in &self.confirmations {
                n = n.max(c.bars_needed(tf));
            }
            if let Entry::FailedBreak { periods, .. } = &self.entry {
                n = n.max(super::failed_break::bars_needed(periods, tf.seconds()));
            }
            if let Entry::LevelCluster { lines, .. } = &self.entry {
                n = n.max(super::level_cluster::bars_needed(lines, tf.seconds()));
            }
            for e in std::iter::once(&self.entry).chain(self.also.iter()) {
                match e {
                    Entry::Vwap { anchor, .. } => {
                        n = n.max(super::flow::vwap_bars_needed(*anchor, tf.seconds()))
                    }
                    Entry::OrderBlock { pivot, max_age, .. } => {
                        n = n.max(super::flow::block_bars_needed(*pivot, *max_age))
                    }
                    Entry::DoublePattern {
                        lookback, pivot, ..
                    } => n = n.max(super::double_pattern::bars_needed(*lookback, *pivot)),
                    _ => {}
                }
            }
        }
        // "Add with the trade at the next zone" reads order blocks on the
        // strategy's own candles.
        if self
            .exits
            .as_ref()
            .and_then(|e| e.pyramid)
            .is_some_and(|w| w.at == super::layering::AddAt::Zone)
        {
            n = n.max(super::layering::zone_bars_needed());
        }
        (n + self.within_bars as usize).min(5_000)
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct Signal {
    pub side: Side,
    pub reason: String,
    pub stop_anchor: f64,
    /// A price the entry aims at by itself (a VWAP fade aims at the VWAP),
    /// used when the strategy sets no target of its own.
    pub target: Option<f64>,
}

/// The breakout as a `Signal`: the stop anchor is the stop measured from the
/// close; `plan` re-measures the same distance from the live ask/bid.
pub fn breakout_signal(
    model: &super::h1_breakout::Model,
    bars: &[Bar],
    server_offset: i64,
) -> Option<Signal> {
    let b = super::h1_breakout::evaluate_h1(model, bars, server_offset)?;
    let stop_anchor = if b.side == Side::Buy {
        b.close - b.stop_distance
    } else {
        b.close + b.stop_distance
    };
    Some(Signal {
        side: b.side,
        reason: b.reason(),
        stop_anchor,
        target: None,
    })
}

/// The main entry alone on the last bar, H4 on UTC (the desk's replay
/// clock). Live and the replays use [`decide`], which adds `also`,
/// `combine` and `confirmations` and takes the broker clock.
pub fn signal(st: &Strategy, bars: &[Bar], markup: &Markup) -> Option<Signal> {
    entry_signal(st, &st.entry, bars, markup, 0)
}

/// What a strategy decision reads.
pub struct Inputs<'a> {
    /// Closed bars of the strategy's timeframe; the last is the signal bar.
    pub bars: &'a [Bar],
    /// Markup of `bars`, with the day/week/month levels.
    pub markup: &'a Markup,
    pub spec: &'a SymbolSpec,
    /// Broker clock, seconds ahead of UTC.
    pub server_offset: i64,
    /// Markup of other bars (earlier windows, higher timeframes) with the
    /// same settings and levels.
    pub markup_at: &'a dyn Fn(&[Bar]) -> Markup,
}

/// The strategy's decision on the last closed bar: its triggers combined,
/// then every confirmation. The same function runs live and in the replays.
pub fn decide(st: &Strategy, inp: &Inputs) -> Option<Signal> {
    decide_live(st, inp, None)
}

/// [`decide`], with order-flow checks reading live exchange delta (`live`)
/// rather than the candle estimate. The live engine passes it; replays do not.
pub fn decide_live(
    st: &Strategy,
    inp: &Inputs,
    live: Option<super::live_flow::LiveDelta>,
) -> Option<Signal> {
    decide_live_with_peer(st, inp, live, None)
}

/// [`decide_live`] with an optional correlated-peer bar lookup for multi-symbol
/// entries such as [`Entry::Smt`].
pub fn decide_live_with_peer<'a>(
    st: &Strategy,
    inp: &Inputs,
    live: Option<super::live_flow::LiveDelta>,
    peer_bars: Option<&'a dyn Fn(&str) -> Option<&'a [Bar]>>,
) -> Option<Signal> {
    let sig = triggered_with_peer(st, inp, peer_bars)?;
    if st.confirmations.is_empty() {
        return Some(sig);
    }
    let tf = crate::candles::Timeframe::parse(&st.timeframe)?;
    let ci = super::confirm::Inputs {
        bars: inp.bars,
        markup: inp.markup,
        spec: inp.spec,
        timeframe: tf,
        server_offset: inp.server_offset,
        markup_at: inp.markup_at,
    };
    st.confirmations
        .iter()
        .all(|c| super::confirm::passes_live(c, sig.side, &ci, live))
        .then_some(sig)
}

fn triggered_with_peer<'a>(
    st: &Strategy,
    inp: &Inputs,
    peer_bars: Option<&'a dyn Fn(&str) -> Option<&'a [Bar]>>,
) -> Option<Signal> {
    let offset = inp.server_offset;
    if st.also.is_empty() {
        return entry_signal_with_peer(st, &st.entry, inp.bars, inp.markup, offset, peer_bars);
    }
    let triggers: Vec<&Entry> = std::iter::once(&st.entry).chain(st.also.iter()).collect();
    if st.combine == Combine::Any {
        return triggers
            .iter()
            .find_map(|e| entry_signal_with_peer(st, e, inp.bars, inp.markup, offset, peer_bars));
    }
    let n = inp.bars.len();
    let window = (st.within_bars.clamp(1, MAX_WITHIN_BARS) as usize).min(n);
    // fired[j][k]: trigger j on the window ending k bars back.
    let mut fired: Vec<Vec<Option<Signal>>> = vec![Vec::with_capacity(window); triggers.len()];
    for k in 0..window {
        let bars = &inp.bars[..n - k];
        let earlier;
        let m = if k == 0 {
            inp.markup
        } else {
            earlier = (inp.markup_at)(bars);
            &earlier
        };
        for (j, e) in triggers.iter().enumerate() {
            fired[j].push(entry_signal_with_peer(st, e, bars, m, offset, peer_bars));
        }
    }
    // A trigger on this bar decides the side; every trigger must have fired
    // that way within the window.
    let side = fired
        .iter()
        .find_map(|f| f.first().and_then(|s| s.as_ref()).map(|s| s.side))?;
    let newest = |f: &Vec<Option<Signal>>| f.iter().flatten().find(|s| s.side == side).cloned();
    let all: Vec<Signal> = fired.iter().map(newest).collect::<Option<Vec<_>>>()?;
    let reason = all
        .iter()
        .map(|s| s.reason.as_str())
        .collect::<Vec<_>>()
        .join(" + ");
    Some(Signal {
        side,
        reason,
        stop_anchor: all[0].stop_anchor,
        target: all[0].target,
    })
}

/// One entry trigger on the last bar. The H1 breakout cuts H4 on the
/// broker clock `server_offset` (0 = UTC).
fn entry_signal(
    st: &Strategy,
    entry: &Entry,
    bars: &[Bar],
    markup: &Markup,
    server_offset: i64,
) -> Option<Signal> {
    entry_signal_with_peer(st, entry, bars, markup, server_offset, None)
}

fn entry_signal_with_peer<'a>(
    st: &Strategy,
    entry: &Entry,
    bars: &[Bar],
    markup: &Markup,
    server_offset: i64,
    peer_bars: Option<&'a dyn Fn(&str) -> Option<&'a [Bar]>>,
) -> Option<Signal> {
    // Owns its trend test (H4 from the same bars); chart bias is not a veto.
    if let Entry::H1Breakout { model } = entry {
        return breakout_signal(model, bars, server_offset);
    }
    if let Entry::Pine { source, inputs } = entry {
        let symbol = st.symbols.first().map(String::as_str).unwrap_or("");
        return super::pine_entry::signal(bars, source, inputs, symbol, &st.timeframe);
    }
    if let Entry::Deterministic { model, .. } = entry {
        if let Err(e) = crate::deterministic::validate_strategy(st) {
            tracing::warn!("{}: {e}", st.id);
            return None;
        }
        // This strategy owns its regime test; learned/chart markup is not a veto.
        return model.evaluate(bars).unwrap_or_else(|e| {
            tracing::warn!("{}: {e}", st.id);
            None
        });
    }
    let last = bars.last()?;
    let i = bars.len() - 1;
    let bullish_bias = markup.bias.direction == "bullish";
    let bearish_bias = markup.bias.direction == "bearish";
    let sig = match entry {
        Entry::Research { model } => model.evaluate(bars)?,
        Entry::Deterministic { .. } | Entry::H1Breakout { .. } | Entry::Pine { .. } => {
            unreachable!("handled above")
        }
        Entry::FailedBreak { periods, .. } => {
            super::failed_break::signal(bars, &markup.periods, periods)?
        }
        Entry::LevelCluster {
            lines,
            width_atr,
            min_lines,
            ..
        } => super::level_cluster::signal(
            bars,
            &markup.periods,
            lines,
            *width_atr,
            *min_lines,
            markup.atr,
        )?,
        Entry::Vwap { anchor, band, mode } => {
            super::flow::vwap_signal(bars, *anchor, *band, *mode, server_offset)?
        }
        Entry::OrderBlock {
            pivot,
            max_age,
            fresh,
        } => super::flow::order_block_signal(bars, *pivot, *max_age, *fresh)?,
        Entry::DoublePattern {
            way,
            tolerance_atr,
            depth_atr,
            lookback,
            pivot,
        } => super::double_pattern::signal(
            bars,
            *way,
            *tolerance_atr,
            *depth_atr,
            *lookback,
            *pivot,
            markup.atr,
        )?,
        Entry::MaCross {
            fast,
            fast_ma,
            slow,
            slow_ma,
            buy,
            sell,
        } => super::ma_cross::signal(bars, *fast_ma, *fast, *slow_ma, *slow, *buy, *sell)?,
        Entry::StructureBreak { kinds } => {
            let e = markup.structure.iter().rev().find(|e| e.index == i)?;
            let name = match e.kind {
                StructureKind::Bos => "bos",
                StructureKind::Choch => "choch",
                StructureKind::Mss => "mss",
            };
            if !kinds.is_empty() && !kinds.iter().any(|k| k.eq_ignore_ascii_case(name)) {
                return None;
            }
            Signal {
                side: if e.bullish { Side::Buy } else { Side::Sell },
                reason: format!(
                    "{} {}",
                    name.to_uppercase(),
                    if e.bullish { "up" } else { "down" }
                ),
                stop_anchor: e.price,
                target: None,
            }
        }
        Entry::LevelBounce { min_touches } => {
            // Do not stop searching because an earlier overlapping zone did not reject.
            let (l, side) = markup
                .levels
                .iter()
                .filter(|l| l.touches >= *min_touches)
                .filter(|l| last.low <= l.hi && last.high >= l.lo)
                .find_map(|l| {
                    if last.close > l.hi {
                        Some((l, Side::Buy))
                    } else if last.close < l.lo {
                        Some((l, Side::Sell))
                    } else {
                        None
                    }
                })?;
            Signal {
                side,
                reason: if side == Side::Buy {
                    format!("bounce off support ×{}", l.touches)
                } else {
                    format!("rejected at resistance ×{}", l.touches)
                },
                stop_anchor: if side == Side::Buy {
                    last.low
                } else {
                    last.high
                },
                target: None,
            }
        }
        Entry::TrendLineBreak { min_score } => {
            let previous = bars.get(i.checked_sub(1)?)?;
            let l = markup
                .trend_lines
                .iter()
                .filter(|l| l.score >= *min_score)
                .find(|l| {
                    let dt = (l.t2 - l.t1) as f64;
                    if dt <= 0.0 {
                        return false;
                    }
                    let at = |t: i64| l.p1 + (l.p2 - l.p1) * (t - l.t1) as f64 / dt;
                    let now = at(last.time);
                    let before = at(previous.time);
                    if !now.is_finite() || !before.is_finite() {
                        return false;
                    }
                    match l.kind.as_str() {
                        "support" => previous.close >= before && last.close < now,
                        "resistance" => previous.close <= before && last.close > now,
                        _ => false,
                    }
                })?;
            Signal {
                side: if l.kind == "support" {
                    Side::Sell
                } else {
                    Side::Buy
                },
                reason: format!("{} trend line broken", l.kind),
                stop_anchor: if l.kind == "support" {
                    last.high
                } else {
                    last.low
                },
                target: None,
            }
        }
        Entry::Smt {
            peer,
            inverted,
            lookback,
            require_full_engulfing,
            two_swing_stop,
            require_htf_irl,
        } => {
            let lookup = peer_bars?;
            let p_bars = lookup(peer)?;
            crate::research::smt::smt_signal(
                bars,
                p_bars,
                peer,
                crate::research::smt::SmtConfig {
                    lookback: *lookback,
                    stop_atr: 1.0,
                    target_r: st.tp_r.max(1.0),
                    spread: 0.0,
                    inverted_peer: *inverted,
                    require_full_engulfing: *require_full_engulfing,
                    two_swing_stop: *two_swing_stop,
                    require_htf_irl: *require_htf_irl,
                },
            )?
        }
    };
    if st.with_bias_only
        && !match sig.side {
            Side::Buy => bullish_bias,
            Side::Sell => bearish_bias,
        }
    {
        return None;
    }
    Some(sig)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Guards {
    pub server_seconds: i64,
    pub open_positions: u32,
    pub bars_since_entry: Option<u32>,
    pub realised_today: f64,
    pub equity: f64,
    pub after_target: Option<crate::settings::AfterTarget>,
    pub reduced_risk_pct: f64,
    pub minimum_overrisk: bool,
    /// A raised position ceiling from the risk override, when one is active.
    /// `None` leaves the strategy's own `max_positions` in force.
    pub position_ceiling: Option<u32>,
    /// True when the admission gate is on and this strategy has not proven
    /// itself out of sample. It then may not open automatically. Default false
    /// (not blocked), so an ungated call behaves exactly as before.
    pub auto_blocked: bool,
    /// The live (bid, ask), when known. The H1 breakout enters at the ask
    /// (long) or bid (short) and measures its stop and target from there, as
    /// the desk does; without it the closed bar's close stands in.
    pub quote: Option<(f64, f64)>,
    /// The moment in UTC seconds, for hours painted in UK time. `None` with
    /// UK hours set refuses the entry rather than guess the clock.
    pub utc_seconds: Option<i64>,
    /// The spread now (ask minus bid, real), for the spread guard.
    pub spread_now: Option<f64>,
    /// The median real spread at this hour, for the spread guard.
    pub spread_median: Option<f64>,
    /// The latest market reopen in the candles, for the open and gap guards.
    pub reopen: Option<super::entry_guards::Reopen>,
    /// The market's usual annualised volatility over the last 100 candles:
    /// what the tick-spike guard compares with.
    pub realised_vol: Option<f64>,
    /// The volatility model's forecast for the next candles, for volatility
    /// targeting; `realised_vol` stands in where the model has none.
    pub vol_forecast: Option<f64>,
    /// The same measured on the last half hour of ticks: sizing takes the
    /// larger of the two, and the tick-spike guard compares them.
    pub tick_vol: Option<f64>,
}
#[derive(Debug, Clone, PartialEq)]
pub enum Blocked {
    Disabled,
    OutOfSession,
    MaxPositions,
    Cooldown,
    DailyLossStop,
    DailyTargetReached,
    NoStop,
    Unaffordable,
    Unproven,
    SpreadTooWide,
    /// A structural stop found no swing, level or break of its kind.
    NoStructure,
    /// The structural stop is tighter or wider than the strategy allows.
    StopOutsideBand,
    /// A next-level target found no level far enough, and has no fallback.
    NoTarget,
    /// Inside the daily rollover (16:55-17:10 New York).
    Rollover,
    /// Too soon after the market reopened, or after a wide reopening gap.
    MarketReopen,
    /// A carry setup whose side the broker's swap does not pay, or whose
    /// swap is not known from the broker.
    NoCarry,
    /// The ticks are moving far more than the candles' usual volatility.
    TickSpike,
}

impl Blocked {
    /// Why the strategy did not enter, in a sentence the owner can act on.
    pub fn words(&self, st: &Strategy, g: &Guards) -> String {
        self.words_in(st, g, "")
    }

    /// [`Blocked::words`] with money said in the account's `currency`
    /// ("50.00 GBP"); a blank currency leaves the bare amount.
    pub fn words_in(&self, st: &Strategy, g: &Guards, currency: &str) -> String {
        match self {
            Blocked::Disabled => "the strategy is off".into(),
            Blocked::OutOfSession => "outside the strategy's trading hours".into(),
            Blocked::MaxPositions => format!("its limit of {} open {} is reached ({} open)",
                g.position_ceiling.unwrap_or(st.max_positions), if g.position_ceiling.unwrap_or(st.max_positions) == 1 { "trade" } else { "trades" }, g.open_positions),
            Blocked::Cooldown => format!("waiting {} bars after its last entry", st.cooldown_bars),
            Blocked::DailyLossStop => format!("today's loss reached its daily stop of {}", crate::signals::copy_stop::money(st.daily_loss_stop, currency)),
            Blocked::DailyTargetReached => "the daily target is reached and trading stops for the day".into(),
            Blocked::NoStop => "no valid stop could be set for this setup".into(),
            Blocked::Unaffordable => "the account cannot afford the smallest lot at this risk".into(),
            Blocked::Unproven => "it has no walk-forward test on record, so the Quality gate lets it alert but not trade; open the strategy and tap Walk-forward test".into(),
            Blocked::NoStructure => "no swing or level of the chosen kind to put the stop beyond".into(),
            Blocked::StopOutsideBand => "the stop at structure is tighter or wider than this strategy allows".into(),
            Blocked::NoTarget => "no level far enough away for the target".into(),
            Blocked::Rollover => "it is the daily rollover (16:55-17:10 New York), when spreads widen".into(),
            Blocked::MarketReopen => "the market has only just reopened, or reopened with a wide gap".into(),
            Blocked::NoCarry => "the broker's swap does not pay this side, or the swap is not known yet".into(),
            Blocked::TickSpike => format!("the market is moving more than {}x its usual volatility right now", st.tick_vol_guard_k),
            Blocked::SpreadTooWide => match g.quote { Some((b, a)) => format!("the spread ({:.2}) is too wide for this setup", a - b), None => "the spread is too wide for this setup".into() },
        }
    }
}

pub fn plan(
    st: &Strategy,
    sig: &Signal,
    last: &Bar,
    spec: &SymbolSpec,
    atr: f64,
    g: &Guards,
) -> Result<BrokerCommand, Blocked> {
    plan_at(st, sig, last, spec, atr, g, &[])
}

/// `plan` with the day/week/month levels a level-capped target reads
/// (`exits.target_at_level`); without levels the target is not capped.
/// Without the signal bar's markup a structural stop or target has nothing
/// to read and refuses the trade (see [`plan_markup`]).
pub fn plan_at(
    st: &Strategy,
    sig: &Signal,
    last: &Bar,
    spec: &SymbolSpec,
    atr: f64,
    g: &Guards,
    periods: &[crate::markup::PeriodLevel],
) -> Result<BrokerCommand, Blocked> {
    plan_with(st, sig, last, spec, atr, g, periods, None)
}

/// `plan` reading the signal bar's markup: its day/week/month levels, and
/// the swings, zones, sessions, gaps and structure breaks that structural
/// stops and targets are placed at. Live and the replays call this.
/// Whether the strategy's main entry is the carry setup.
pub fn is_carry(st: &Strategy) -> bool {
    std::iter::once(&st.entry).chain(st.also.iter())
        .any(|e| matches!(e, Entry::Research { model } if model.setup == crate::research::setups::Setup::Carry))
}

pub fn plan_markup(
    st: &Strategy,
    sig: &Signal,
    last: &Bar,
    spec: &SymbolSpec,
    atr: f64,
    g: &Guards,
    markup: &Markup,
) -> Result<BrokerCommand, Blocked> {
    plan_with(st, sig, last, spec, atr, g, &markup.periods, Some(markup))
}

fn refused(r: sx::Refusal) -> Blocked {
    match r {
        sx::Refusal::NoStructure => Blocked::NoStructure,
        sx::Refusal::OutsideBand => Blocked::StopOutsideBand,
        sx::Refusal::NoTarget => Blocked::NoTarget,
    }
}

#[allow(clippy::too_many_arguments)]
fn plan_with(
    st: &Strategy,
    sig: &Signal,
    last: &Bar,
    spec: &SymbolSpec,
    atr: f64,
    g: &Guards,
    periods: &[crate::markup::PeriodLevel],
    markup: Option<&Markup>,
) -> Result<BrokerCommand, Blocked> {
    if !st.enabled {
        return Err(Blocked::Disabled);
    }
    if g.auto_blocked {
        return Err(Blocked::Unproven);
    }
    if !st.session.allows_at(g.server_seconds, g.utc_seconds) {
        return Err(Blocked::OutOfSession);
    }
    if g.open_positions >= g.position_ceiling.unwrap_or(st.max_positions) {
        return Err(Blocked::MaxPositions);
    }
    if g.bars_since_entry
        .is_some_and(|since| since < st.cooldown_bars)
    {
        return Err(Blocked::Cooldown);
    }
    if st.daily_loss_stop > 0.0 && g.realised_today <= -st.daily_loss_stop {
        return Err(Blocked::DailyLossStop);
    }
    if matches!(g.after_target, Some(crate::settings::AfterTarget::Stop)) {
        return Err(Blocked::DailyTargetReached);
    }
    if crate::execution::validate_spec(spec).is_err() || !g.equity.is_finite() || g.equity <= 0.0 {
        return Err(Blocked::Unaffordable);
    }
    // The rollover and reopen guards read when the order goes out: as the
    // signal candle closes (`utc_seconds` is its open).
    let entry_utc = g.utc_seconds.map(|t| {
        t + crate::candles::Timeframe::parse(&st.timeframe)
            .map(|tf| tf.seconds())
            .unwrap_or(0)
    });
    if st.rollover_guard && entry_utc.is_some_and(super::entry_guards::in_rollover) {
        return Err(Blocked::Rollover);
    }
    if (st.open_guard_minutes > 0 || st.gap_guard_atr > 0.0)
        && entry_utc.is_some_and(|now| {
            super::entry_guards::reopen_blocks(
                g.reopen,
                now,
                atr,
                st.open_guard_minutes,
                st.gap_guard_atr,
            )
        })
    {
        return Err(Blocked::MarketReopen);
    }
    if super::entry_guards::spread_too_wide(st.spread_guard_k, g.spread_now, g.spread_median) {
        return Err(Blocked::SpreadTooWide);
    }
    if super::entry_guards::tick_spike(st.tick_vol_guard_k, g.realised_vol, g.tick_vol) {
        return Err(Blocked::TickSpike);
    }
    if is_carry(st) && !spec.swap_per_lot_night(sig.side).is_some_and(|m| m > 0.0) {
        return Err(Blocked::NoCarry);
    }
    let buy = sig.side == Side::Buy;
    let pip = spec.pip_size();
    // The versioned deterministic model defines the protective stop.
    let native = matches!(&st.entry, Entry::Deterministic { .. });
    // A stop at structure replaces every other stop rule, the H1 breakout's
    // ATR distance included; it is never turned back into an ATR stop.
    let structural = st.stop.is_structural() && !native;
    let quote = g
        .quote
        .filter(|(b, a)| b.is_finite() && a.is_finite() && *b > 0.0 && *a >= *b);
    let breakout = match &st.entry {
        Entry::H1Breakout { model } => Some(model),
        _ => None,
    };
    let spread_check = |distance: f64| -> Result<(), Blocked> {
        if let (Some(model), Some((bid, ask))) = (breakout, quote) {
            if model.max_spread_fraction > 0.0 && (ask - bid) / distance > model.max_spread_fraction
            {
                return Err(Blocked::SpreadTooWide);
            }
        }
        Ok(())
    };
    // The H1 breakout's stop is a distance (ATR multiple, floored at its own
    // minimum and the broker's), measured from where the order fills.
    let breakout_distance = match breakout {
        Some(_) if !structural => {
            let distance = (last.close - sig.stop_anchor)
                .abs()
                .max(spec.stops_level_points.max(0) as f64 * spec.point);
            spread_check(distance)?;
            Some(distance)
        }
        _ => None,
    };
    // The H1 breakout enters at the live ask/bid and measures from there.
    let entry = match (breakout, quote) {
        (Some(_), Some((bid, ask))) => {
            if buy {
                ask
            } else {
                bid
            }
        }
        _ => last.close,
    };
    let tf_seconds = crate::candles::Timeframe::parse(&st.timeframe)
        .map(|tf| tf.seconds())
        .unwrap_or(0);
    let ctx = markup.map(|m| sx::Ctx {
        markup: m,
        side: sig.side,
        entry,
        atr,
        pip,
        bar_time: last.time,
        tf_seconds,
    });
    let raw_stop = if let Some(d) = breakout_distance {
        if buy { entry - d } else { entry + d }
    } else if native {
        sig.stop_anchor
    } else if structural {
        if !(atr.is_finite() && atr > 0.0) || !entry.is_finite() {
            return Err(Blocked::NoStructure);
        }
        let c = ctx.as_ref().ok_or(Blocked::NoStructure)?;
        st.stop
            .structural(c)
            .expect("structural")
            .map_err(refused)?
    } else {
        match &st.stop {
            StopMode::LastSwing { pad_atr } => {
                let pad = atr * pad_atr;
                if buy {
                    sig.stop_anchor.min(last.low) - pad
                } else {
                    sig.stop_anchor.max(last.high) + pad
                }
            }
            StopMode::Atr { multiple } => {
                if buy {
                    entry - atr * multiple
                } else {
                    entry + atr * multiple
                }
            }
            StopMode::Pips { pips } => {
                if buy {
                    entry - pips * pip
                } else {
                    entry + pips * pip
                }
            }
            StopMode::Swing { .. } | StopMode::Level { .. } | StopMode::StructureBreak { .. } => {
                unreachable!("structural above")
            }
        }
    };
    if !entry.is_finite()
        || entry <= 0.0
        || !raw_stop.is_finite()
        || raw_stop <= 0.0
        || (buy && raw_stop >= entry)
        || (!buy && raw_stop <= entry)
    {
        return Err(Blocked::NoStop);
    }
    // Round a protective stop outward to the actual tick grid, not just digits.
    let stop = if buy {
        (raw_stop / spec.tick_size).floor() * spec.tick_size
    } else {
        (raw_stop / spec.tick_size).ceil() * spec.tick_size
    };
    let distance = (entry - stop).abs();
    if distance <= 0.0 || distance + 1e-9 < spec.stops_level_points.max(0) as f64 * spec.point {
        return Err(Blocked::NoStop);
    }
    if structural {
        spread_check(distance)?;
    }
    let reducing = matches!(g.after_target, Some(crate::settings::AfterTarget::Reduce));
    let risk_pct = if reducing {
        g.reduced_risk_pct.min(st.risk_pct)
    } else {
        st.risk_pct
    };
    let risk_cash = g.equity * risk_pct / 100.0;
    let per_lot = crate::execution::loss_to_stop(spec, entry, stop, 1.0)
        .map_err(|_| Blocked::Unaffordable)?;
    let volume = if native {
        crate::deterministic::size(risk_cash, per_lot, spec, g.minimum_overrisk && !reducing)
    } else {
        crate::execution::size_for_budget(spec, risk_cash, per_lot, !reducing)
    }
    .map_err(|_| Blocked::Unaffordable)?;
    let volume = super::entry_guards::vol_target_lots(
        volume,
        spec,
        entry,
        g.equity,
        super::entry_guards::sizing_vol(g.vol_forecast.or(g.realised_vol), g.tick_vol),
        st.vol_target_pct,
        st.vol_max_leverage,
    )
    .ok_or(Blocked::Unaffordable)?;
    if volume * per_lot >= g.equity && !(native && g.minimum_overrisk && !reducing) {
        return Err(Blocked::Unaffordable);
    }
    if volume * per_lot > risk_cash + 1e-9 {
        tracing::warn!(target: "talyon_core::strategy", "{}: minimum-lot risk {:.2} ({:.2}% equity), target {:.2}; execution policy decides whether the minimum-lot exception applies", st.name, volume * per_lot, volume * per_lot / g.equity * 100.0, risk_cash);
    }
    let tp_r = match &st.target {
        Some(sx::TargetMode::RMultiple { r }) => *r,
        _ => st.tp_r,
    };
    if !tp_r.is_finite() || tp_r < 0.0 {
        return Err(Blocked::NoStop);
    }
    let tp = if let Some(sx::TargetMode::NextLevel {
        kinds,
        min_r,
        buffer_atr,
        buffer_pips,
        fallback_r,
    }) = &st.target
    {
        // At structure: short of the next level, measured on the placed stop.
        let c = ctx.as_ref().ok_or(Blocked::NoTarget)?;
        let raw = sx::next_level_target(
            c,
            distance,
            kinds,
            *min_r,
            *buffer_atr,
            *buffer_pips,
            *fallback_r,
        )
        .map_err(refused)?;
        if !raw.is_finite() || raw <= 0.0 {
            return Err(Blocked::NoTarget);
        }
        spec.round_price((raw / spec.tick_size).round() * spec.tick_size)
    } else if let (
        None,
        Entry::FailedBreak {
            periods: which,
            aim,
        },
    ) = (&st.target, &st.entry)
    {
        // Back into the range the break failed from: its middle or other end.
        let raw =
            super::failed_break::target(periods, which, sig.side, entry, sig.stop_anchor, *aim)
                .ok_or(Blocked::NoTarget)?;
        spec.round_price((raw / spec.tick_size).round() * spec.tick_size)
    } else if let (
        None,
        Entry::LevelCluster {
            lines,
            width_atr,
            min_lines,
            aim,
        },
    ) = (&st.target, &st.entry)
    {
        // The next cluster (or line) the other way, at least the risk away.
        let raw = super::level_cluster::target(
            periods, lines, *width_atr, *min_lines, atr, sig.side, entry, distance, *aim,
        )
        .ok_or(Blocked::NoTarget)?;
        spec.round_price((raw / spec.tick_size).round() * spec.tick_size)
    } else if let (None, true, Some(aim)) = (&st.target, tp_r <= 0.0, sig.target) {
        // The entry's own aim (a VWAP fade: back to VWAP), still ahead of the entry.
        if !aim.is_finite() || (aim - entry) * sig.side.sign() <= 0.0 {
            return Err(Blocked::NoTarget);
        }
        spec.round_price((aim / spec.tick_size).round() * spec.tick_size)
    } else {
        let tp_r = if tp_r > 0.0 { tp_r } else { FALLBACK_TARGET_R };
        // The breakout's target is tp_r times its unrounded distance, as the desk sets it.
        let mut raw = entry + sig.side.sign() * breakout_distance.unwrap_or(distance) * tp_r;
        if let Some((_, capped)) = st.exits.as_ref().and_then(|e| match markup {
            Some(m) => e.level_target_markup(m, sig.side, entry, raw, distance, atr),
            None => e.level_target(periods, sig.side, entry, raw, distance, atr),
        }) {
            raw = capped;
        }
        if !raw.is_finite() || raw <= 0.0 {
            return Err(Blocked::NoStop);
        }
        spec.round_price((raw / spec.tick_size).round() * spec.tick_size)
    };
    if tp <= 0.0 {
        return Err(Blocked::NoTarget);
    }
    Ok(BrokerCommand::Market {
        symbol: spec.symbol.clone(),
        side: sig.side,
        volume,
        sl: spec.round_price(stop),
        tp,
        comment: st.tag(),
    })
}

/// A setup an Alert-mode strategy found: what it would place, kept until its
/// bar has passed so the owner can place it with one tap. `id` is the same
/// mutation id Auto would have used, so placing it twice replays the first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrategyAlert {
    pub id: String,
    pub strategy_id: String,
    pub name: String,
    pub symbol: String,
    pub side: Side,
    pub volume: f64,
    /// The price the plan was measured from (ask for a buy, bid for a sell).
    pub price: f64,
    pub sl: f64,
    pub tp: f64,
    pub at_ms: i64,
    pub expires_ms: i64,
    pub command: BrokerCommand,
    /// What became of it: None while it waits.
    #[serde(default)]
    pub decided: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct StrategyStats {
    pub id: String,
    pub open: u32,
    pub closed: u32,
    pub wins: u32,
    pub losses: u32,
    pub realised: f64,
    pub realised_today: f64,
    pub floating: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
    /// A plain sentence about live order flow: why it was switched off, or
    /// that it can be switched on again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
    /// For a strategy with an order-flow check: "live", "starting" or "down".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_flow: Option<String>,
    /// Live regime guard health (`healthy`, `caution`, or `paused`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<super::regime_guard::RegimeHealth>,
    /// Live vs backtest drift reading, once the monitor has enough trades.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drift: Option<super::drift::DriftVerdict>,
}

/// Net closed P&L per closed position owned by `st`, ordered oldest → newest.
pub fn closed_position_pnls(st: &Strategy, deals: &[Deal]) -> Vec<f64> {
    let tag = st.tag();
    let owned: std::collections::HashSet<i64> = deals
        .iter()
        .filter(|d| d.entry == DealEntry::In && d.comment.split('#').next() == Some(tag.as_str()))
        .map(|d| d.position_id)
        .collect();
    let mut by_pos: std::collections::BTreeMap<i64, (i64, f64)> = std::collections::BTreeMap::new();
    let mut seen = std::collections::HashSet::new();
    for d in deals {
        if !owned.contains(&d.position_id) || !seen.insert(d.ticket) {
            continue;
        }
        if matches!(d.entry, DealEntry::Out | DealEntry::InOut) {
            let entry = by_pos.entry(d.position_id).or_insert((d.time, 0.0));
            if d.time > entry.0 {
                entry.0 = d.time;
            }
            entry.1 += d.net();
        }
    }
    let mut rows: Vec<(i64, f64)> = by_pos.into_values().collect();
    rows.sort_by_key(|(t, _)| *t);
    rows.into_iter().map(|(_, net)| net).collect()
}
pub fn stats(
    st: &Strategy,
    deals: &[Deal],
    positions: &[Position],
    midnight: i64,
) -> StrategyStats {
    let tag = st.tag();
    let report = crate::research::scorecard::calculate(deals, positions, &[]);
    let owned: std::collections::HashSet<i64> = deals
        .iter()
        .filter(|d| d.entry == DealEntry::In && d.comment.split('#').next() == Some(tag.as_str()))
        .map(|d| d.position_id)
        .collect();
    let mut out = StrategyStats {
        id: st.id.clone(),
        ..Default::default()
    };
    for score in report.scores.iter().filter(|r| r.source == tag) {
        out.closed += score.closed as u32;
        out.wins += score.wins as u32;
        out.losses += score.losses as u32;
        out.realised += score.net;
    }
    let mut seen = std::collections::HashSet::new();
    out.realised_today = deals
        .iter()
        .filter(|d| owned.contains(&d.position_id) && d.time >= midnight && seen.insert(d.ticket))
        .map(Deal::net)
        .sum();
    let open = own_positions(st, positions);
    out.open = open.len() as u32;
    out.floating = open.iter().map(|p| p.profit + p.swap).sum();
    out
}

/// What a strategy's trades made in `deals` (net), by position: the position
/// is the strategy's when its opening deal carries the tag, or when the ledger
/// owns its ticket (`owned`; the entry may be older than `deals`). Closing
/// deals carry the broker's comment ("[sl 2001.5]", or none after a partial
/// close), so a tag match on them alone misses the profit and loss.
pub fn realised(st: &Strategy, deals: &[Deal], owned: &std::collections::HashSet<i64>) -> f64 {
    let tag = st.tag();
    let mut positions: std::collections::HashSet<i64> = owned.clone();
    positions.extend(
        deals
            .iter()
            .filter(|d| d.comment.split('#').next() == Some(tag.as_str()))
            .map(|d| d.position_id),
    );
    let mut seen = std::collections::HashSet::new();
    deals
        .iter()
        .filter(|d| positions.contains(&d.position_id) && seen.insert(d.ticket))
        .map(Deal::net)
        .sum()
}

pub fn own_positions<'a>(st: &Strategy, positions: &'a [Position]) -> Vec<&'a Position> {
    let tag = st.tag();
    positions
        .iter()
        .filter(|p| p.comment.split('#').next() == Some(tag.as_str()))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BacktestTrade {
    pub time: i64,
    pub side: Side,
    pub entry: f64,
    pub exit: f64,
    pub stop: f64,
    pub target: f64,
    pub r: f64,
    pub reason: String,
    pub outcome: String,
    /// When the position was filled and closed (UTC seconds); `time` is the
    /// signal candle's open. Zero in older results.
    #[serde(default)]
    pub entry_time: i64,
    #[serde(default)]
    pub exit_time: i64,
    /// Lots at the strategy's risk % of the money pass's balance (see
    /// [`Backtest::money`]); 0 when that balance could not size it.
    #[serde(default)]
    pub lots: f64,
    /// The money it made or lost at those lots.
    #[serde(default)]
    pub profit: f64,
    /// The worst and best it stood while open, in R from the fill (MAE is 0
    /// or below, MFE 0 or above). On the candle or minute it closed in only
    /// the exit price counts, since the order inside it is unknown.
    #[serde(default)]
    pub mae_r: f64,
    #[serde(default)]
    pub mfe_r: f64,
    /// The strategy that took it, in a group's combined result (B2); empty
    /// in a single strategy's.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub strategy: String,
    /// The planned risk in price (planned entry to initial stop) the trade's
    /// R is measured on; 0 in older results.
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub risk: f64,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Backtest {
    pub id: String,
    pub symbol: String,
    pub timeframe: String,
    pub bars: usize,
    pub from: i64,
    pub to: i64,
    pub trades: usize,
    pub wins: usize,
    pub losses: usize,
    pub total_r: f64,
    pub max_drawdown_r: f64,
    pub signals: usize,
    pub blocked: std::collections::BTreeMap<String, usize>,
    pub sample: Vec<BacktestTrade>,
    /// Sum of the winning and of the losing closed trades' R (losses as a
    /// positive number), over every closed trade, not only `sample`: profit
    /// factor is `gross_win_r / gross_loss_r`.
    #[serde(default)]
    pub gross_win_r: f64,
    #[serde(default)]
    pub gross_loss_r: f64,
    /// The closed trades split at the middle of the tested candles, by when
    /// each opened: an edge that holds shows in both halves.
    #[serde(default)]
    pub first_half_trades: usize,
    #[serde(default)]
    pub first_half_r: f64,
    #[serde(default)]
    pub second_half_trades: usize,
    #[serde(default)]
    pub second_half_r: f64,
    /// The running total of R after each closed trade, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curve: Vec<f64>,
    /// Trades that closed within +-0.05 R after costs: neither a win nor a
    /// loss. `wins + losses + breakeven == trades`; win rate is
    /// `wins / (wins + losses)`.
    #[serde(default)]
    pub breakeven: usize,
    /// True when R is after the modelled spread, slippage and gaps.
    #[serde(default)]
    pub after_costs: bool,
    /// The closed trades split by session, hours block and weekday (UK time).
    #[serde(default)]
    pub by_session: super::backtest_sessions::SessionBreakdown,
    /// The commission and swap charged, or `None` when the replay charged
    /// only the spread and slippage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub costs: Option<super::backtest_costs::Costs>,
    /// Swap over the closed trades in R (negative is a charge) and the
    /// commission in R (a positive number, charged). Both are in `total_r`.
    #[serde(default)]
    pub swap_r: f64,
    #[serde(default)]
    pub commission_r: f64,
    /// What the exits were read from: "bars" (whole candles, the order inside
    /// each unknown), "m1" (minute by minute) or "ticks" (real ticks).
    #[serde(default = "bars_quality")]
    pub data_quality: String,
    /// Why the quality is lower than asked for, when it is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub data_note: String,
    /// Set when the strategy has an order-flow check: replays read order flow
    /// estimated from candle volume, never the live exchange feed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub flow_note: String,
    /// The closed trades in money: a starting balance, the strategy's risk %
    /// sized to the lot step, the curves and the ratios.
    #[serde(default)]
    pub money: super::backtest_money::MoneyResult,
    /// True when `sample` lists every closed trade; false when it stops at
    /// [`BacktestOptions::max_trades`] (older results stopped at 200).
    #[serde(default)]
    pub trades_listed_all: bool,
    /// Walk-forward split, deflated Sharpe and Monte Carlo over the trades
    /// (B7); only on the detailed tests the app runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub robustness: Option<super::backtest_robust::Robustness>,
    /// When each closed trade closed, in the order of `curve`: every one,
    /// unlike `sample` (capped) and the money pass (sized trades only). For
    /// the walk-forward split; never sent.
    #[serde(skip)]
    pub exit_times: Vec<i64>,
}
fn bars_quality() -> String {
    "bars".into()
}

/// A trade this close to zero R after costs is a scratch, not a win or loss.
const BREAKEVEN_R: f64 = 0.05;
/// Slippage on a market fill, as a fraction of the spread.
const SLIPPAGE_OF_SPREAD: f64 = 0.25;

/// The spread the replay charges, in price units, at `price`. The symbol spec
/// carries no live spread, so this is a per-market default: gold 0.30; Bitcoin
/// 0.05% of price; FX majors 1.2 pips; indices 1.5 points; anything else 2 pips.
pub fn assumed_spread(spec: &SymbolSpec, price: f64) -> f64 {
    let s: String = spec
        .symbol
        .trim()
        .to_ascii_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if s.starts_with("XAU") || s.starts_with("GOLD") {
        return 0.30;
    }
    if s.starts_with("BTC") || s.starts_with("XBT") || s.starts_with("BITCOIN") {
        return price.abs() * 0.0005;
    }
    let pip = spec.pip_size();
    if crate::model::is_index(&spec.symbol) {
        return 1.5 * pip;
    }
    const MAJORS: [&str; 7] = [
        "EURUSD", "GBPUSD", "USDJPY", "USDCHF", "AUDUSD", "NZDUSD", "USDCAD",
    ];
    if MAJORS.iter().any(|m| s.starts_with(m)) {
        return 1.2 * pip;
    }
    2.0 * pip
}

/// What a replay charges and sees beyond the candles themselves.
#[derive(Debug, Clone, Default)]
pub struct BacktestOptions<'a> {
    /// Commission and swap, or `None` for the spread and slippage only.
    pub costs: Option<super::backtest_costs::Costs>,
    /// The balance lots are sized from at the strategy's risk %, and the
    /// money pass starts from; 0 means 10,000.
    pub account: f64,
    /// The money pass risks the balance at each entry, not the start.
    pub compounding: bool,
    /// M1 candles over the same span, oldest first, or `None`. With them the
    /// replay walks each held candle minute by minute (see [`backtest_with`]).
    pub m1: Option<&'a [Bar]>,
    /// Real ticks, or `None`. Where they cover a held candle the replay
    /// walks every tick at its real bid and ask (see [`backtest_with`]);
    /// where they do not, it falls back to `m1`, then the whole candle.
    pub ticks: Option<&'a dyn super::ticks::TickSource>,
    /// The most trades the result lists in `sample` (0: [`DEFAULT_MAX_TRADES`]).
    /// The totals always count every trade.
    pub max_trades: usize,
    /// B7: Per-timestamp DST broker zone (overrides fixed `server_offset` on every bar & rollover).
    pub per_bar_dst: Option<super::dst::BrokerZone>,
    /// The money pass's quote-to-account rate, for a spec whose tick value
    /// is in the quote currency (research replays of JPY or CAD pairs).
    /// `None` (the default) takes the spec's money as it is. R and the
    /// trades never depend on it.
    pub to_account: Option<super::fx_convert::ToAccount<'a>>,
    /// Decide on at most this many of the latest candles, as the live engine
    /// does, instead of all the history so far, which makes a long replay
    /// quadratic. Never fewer than the strategy needs. 0 reads them all.
    pub decide_on: usize,
}

/// The price a position closes at on this tick: the bid for a buy, the ask
/// for a sell, as a candle of one price for [`exit_on`].
fn tick_seg(side: Side, t: &super::ticks::Tick) -> Bar {
    let p = if side == Side::Buy { t.bid } else { t.ask };
    Bar {
        time: t.time_ms.div_euclid(1000),
        open: p,
        high: p,
        low: p,
        close: p,
        volume: 0.0,
    }
}

/// The M1 candles from `from` up to `to` (open times), moving `at` on: the
/// candles asked for move forward, so the whole replay reads the series once.
fn minutes_in<'m>(m1: &'m [Bar], at: &mut usize, from: i64, to: i64) -> &'m [Bar] {
    while *at < m1.len() && m1[*at].time < from {
        *at += 1;
    }
    let mut end = *at;
    while end < m1.len() && m1[end].time < to {
        end += 1;
    }
    &m1[*at..end]
}

/// The trade a replay holds.
#[derive(Debug, Clone)]
struct OpenTrade {
    side: Side,
    /// The planned entry (the signal candle's close): the R unit is from
    /// here to the initial stop, whatever the fill.
    entry: f64,
    entry_fill: f64,
    stop: f64,
    target: f64,
    /// The signal candle's open (what the hours guard checked).
    opened: i64,
    /// When the position was filled.
    entered: i64,
    reason: String,
    initial: f64,
    atr: f64,
    lots: f64,
    /// Partials booked so far: R, the share still open, steps done.
    part_r: f64,
    left: f64,
    taken: usize,
    /// Swap so far, in R, and the time it is counted up to.
    swap_r: f64,
    swap_to: i64,
    /// The worst and best it has stood, in R from the fill.
    mae: f64,
    mfe: f64,
}
impl OpenTrade {
    fn risk(&self) -> f64 {
        (self.entry - self.initial).abs()
    }
    /// Counts a stretch whose worst and best prices were these.
    fn excursion(&mut self, worst: f64, best: f64) {
        let risk = self.risk();
        if risk <= 0.0 {
            return;
        }
        let s = self.side.sign();
        self.mae = self.mae.min((worst - self.entry_fill) * s / risk);
        self.mfe = self.mfe.max((best - self.entry_fill) * s / risk);
    }
    /// [`Self::excursion`] over a whole stretch that did not close it.
    fn excursion_over(&mut self, seg: &Bar) {
        let (worst, best) = if self.side == Side::Buy {
            (seg.low, seg.high)
        } else {
            (seg.high, seg.low)
        };
        self.excursion(worst, best);
    }
}

/// Whether one stretch of price (a candle, or one of its M1 candles) closes
/// the trade, booking any partials it reaches. Returns the exit price and
/// outcome. A stretch that reaches both the stop and the target is read as
/// the stop: which came first is unknown, so the worse.
///
/// `sell_spread` adds the bid-to-ask spread onto bid-quoted bars for Sell exits
/// (B6); real-tick segments already carry the ask price and pass `0.0`.
fn exit_on(
    t: &mut OpenTrade,
    seg: &Bar,
    slip: f64,
    sell_spread: f64,
    plan_partials: Option<&super::exits::StrategyExits>,
) -> Option<(f64, &'static str)> {
    let buy = t.side == Side::Buy;
    let sign = t.side.sign();
    let ask_add = if buy { 0.0 } else { sell_spread };
    let hit_stop = if buy {
        seg.low <= t.stop
    } else {
        seg.high + ask_add >= t.stop
    };
    let hit_target = t.target > 0.0
        && if buy {
            seg.high >= t.target
        } else {
            seg.low + ask_add <= t.target
        };
    let risk = t.risk();
    // Partials reached, each at its own price (a limit, no slippage), shares
    // of the opening size. None when the stretch also reaches the stop.
    let mut all_out = None;
    if let (false, Some(plan), true) = (hit_stop, plan_partials, risk > 0.0) {
        let reach = if hit_target {
            t.target
        } else if buy {
            seg.high
        } else {
            seg.low + ask_add
        };
        while let Some(p) = plan.partials.get(t.taken) {
            let level = t.entry + sign * p.at_r * risk;
            if (reach - level) * sign < 0.0 {
                break;
            }
            let share = (p.close_pct / 100.0).min(t.left);
            t.part_r += share * (level - t.entry_fill) * sign / risk;
            t.left -= share;
            t.taken += 1;
            if t.left <= 1e-9 {
                all_out = Some(level);
                break;
            }
        }
    }
    if hit_stop {
        // A stretch that opens beyond the stop fills at its open.
        let open_px = seg.open + ask_add;
        let gapped = if buy {
            open_px <= t.stop
        } else {
            open_px >= t.stop
        };
        let fill = if gapped { open_px } else { t.stop };
        let outcome = if (t.stop - t.entry) * sign >= 0.0 {
            "managed_stop"
        } else {
            "stop"
        };
        return Some((fill - sign * slip, outcome));
    }
    if let Some(level) = all_out {
        return Some((level, "partials"));
    }
    if hit_target {
        return Some((t.target, "target"));
    }
    None
}

/// R replay after costs. Each trade pays the assumed spread once (the entry
/// fills at the bar close plus the spread) and slippage of 0.25 x spread on the
/// entry and on a stop exit; a limit target fills at the target with no
/// slippage. A bar that opens beyond the stop fills at its open, not the stop;
/// a target the bar opens beyond still fills at the target (no positive gap).
/// R is measured on the planned risk (entry to initial stop). Exits within
/// +-0.05 R are counted as breakeven. This plain form charges no commission
/// or swap: [`backtest_with`] does, and is what the engine runs. Margin is not
/// modelled, and this is not evidence that an account can grow.
pub fn backtest(
    st: &Strategy,
    symbol: &str,
    timeframe: &str,
    bars: &[Bar],
    spec: &SymbolSpec,
    markup_at: impl Fn(&[Bar]) -> Markup,
    server_offset: i64,
    warmup: usize,
) -> Backtest {
    backtest_with(
        st,
        symbol,
        timeframe,
        bars,
        spec,
        markup_at,
        server_offset,
        warmup,
        &BacktestOptions::default(),
    )
}

/// The most trades a result lists when [`BacktestOptions::max_trades`] is 0.
pub const DEFAULT_MAX_TRADES: usize = 200;

/// One closed trade as a replay keeps it, for the totals.
#[derive(Debug, Clone)]
struct Closed {
    trade: BacktestTrade,
    /// The planned risk in price, and the strategy's risk % (for the money pass).
    risk: f64,
    risk_pct: f64,
    swap_r: f64,
    commission_r: f64,
}

/// One strategy stepping through the candles: what it holds and what it has
/// closed. [`backtest_with`] runs one; [`backtest_group`] runs several on
/// one account, bar by bar, so they share a limit of open trades.
struct Replay<'r> {
    st: Strategy,
    bars: &'r [Bar],
    spec: &'r SymbolSpec,
    server_offset: i64,
    opts: &'r BacktestOptions<'r>,
    out: Backtest,
    account: f64,
    m1: Option<&'r [Bar]>,
    tf_seconds: i64,
    m1_at: usize,
    /// Candles held over, those of them M1 candles covered, and those ticks did.
    held: usize,
    walked: usize,
    ticked: usize,
    /// The middle of the candles the strategy decides on.
    half: i64,
    open: Option<OpenTrade>,
    last_entry_index: Option<usize>,
    plan_exits: Option<super::exits::StrategyExits>,
    plan_partials: Option<super::exits::StrategyExits>,
    plan_close: Option<super::exits::StrategyExits>,
    closed: Vec<Closed>,
    /// Write the strategy's id on each trade (a group's parts).
    tag_trades: bool,
    /// Real spreads seen per hour, for the spread guard (only filled when it is on).
    spreads: super::entry_guards::SpreadProfile,
    /// The open trade's risk % when volatility targeting or the leverage cap
    /// sized it (the money pass sizes it at that), else `None`.
    open_risk_pct: Option<f64>,
}

impl<'r> Replay<'r> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        st: &Strategy,
        symbol: &str,
        timeframe: &str,
        bars: &'r [Bar],
        spec: &'r SymbolSpec,
        server_offset: i64,
        warmup: usize,
        opts: &'r BacktestOptions<'r>,
    ) -> Self {
        let out = Backtest {
            id: st.id.clone(),
            symbol: symbol.into(),
            timeframe: timeframe.into(),
            bars: bars.len(),
            after_costs: true,
            from: bars.first().map(|b| b.time).unwrap_or(0),
            to: bars.last().map(|b| b.time).unwrap_or(0),
            costs: opts.costs.clone(),
            data_quality: "bars".into(),
            flow_note: if super::live_flow::uses_flow(st) {
                super::live_flow::ESTIMATED_NOTE.into()
            } else {
                String::new()
            },
            ..Default::default()
        };
        let half = bars
            .get(warmup)
            .map_or(0, |b| b.time + (out.to - b.time) / 2);
        let st = Strategy {
            enabled: true,
            ..st.clone()
        };
        // The strategy's own plan, unless it is set to the account's Trade
        // management: the house rules are in pips per symbol and are not
        // replayed here (the portfolio replay models them).
        let plan_exits = st.own_exits(false).cloned().filter(|e| e.manages_stop());
        let plan_partials = st
            .own_exits(false)
            .cloned()
            .filter(|e| !e.partials.is_empty());
        let plan_close = st
            .own_exits(false)
            .cloned()
            .filter(|e| e.close_past_average > 0 || e.exit_after_bars > 0);
        Self {
            st,
            bars,
            spec,
            server_offset,
            opts,
            out,
            account: if opts.account > 0.0 {
                opts.account
            } else {
                10_000.0
            },
            m1: opts.m1.filter(|m| !m.is_empty()),
            tf_seconds: crate::candles::Timeframe::parse(timeframe)
                .map(|t| t.seconds())
                .unwrap_or(0),
            m1_at: 0,
            held: 0,
            walked: 0,
            ticked: 0,
            half,
            open: None,
            last_entry_index: None,
            plan_exits,
            plan_partials,
            plan_close,
            closed: Vec::new(),
            tag_trades: false,
            spreads: Default::default(),
            open_risk_pct: None,
        }
    }

    /// Where candle `i` ends: the next candle's open, or its own length.
    fn bar_end(&self, i: usize) -> i64 {
        let own = if self.tf_seconds > 0 {
            self.bars[i].time + self.tf_seconds
        } else {
            i64::MAX
        };
        self.bars.get(i + 1).map_or(own, |n| n.time.min(own))
    }

    /// Commission for the round trip, in R, of a trade.
    fn commission_r(&self, t: &OpenTrade) -> f64 {
        self.opts.costs.as_ref().map_or(0.0, |c| {
            super::backtest_costs::per_lot_to_r(
                2.0 * c.commission_per_lot_side,
                self.spec,
                t.risk(),
            )
        })
    }

    /// Per-timestamp DST broker offset (B7), or the fixed `server_offset` when none is set.
    fn offset_at(&self, ts: i64) -> i64 {
        self.opts
            .per_bar_dst
            .map(|zone| super::dst::server_offset_at(ts, zone))
            .unwrap_or(self.server_offset)
    }

    /// Current rolling drawdown in R across closed replay trades (for drawdown risk throttle).
    fn rolling_drawdown_r(&self) -> f64 {
        let mut eq = 0.0_f64;
        let mut peak = 0.0_f64;
        for c in &self.closed {
            eq += c.trade.r;
            if eq > peak {
                peak = eq;
            }
        }
        (peak - eq).max(0.0)
    }

    /// Volatility-regime filter: true when the current bar's ATR percentile over up to 100 bars
    /// sits inside `[min_atr_percentile, max_atr_percentile]`.
    fn volatility_regime_ok(&self, window: &[Bar]) -> bool {
        volatility_regime_ok(&self.st, window)
    }

    /// Swap for the rollovers from what is counted so far to `until`.
    fn charge_swap(&self, t: &mut OpenTrade, until: i64) {
        use super::backtest_costs as bc;
        if let Some(c) = &self.opts.costs {
            let nights = bc::swap_nights(c, t.swap_to, until, self.offset_at(until));
            if nights > 0.0 {
                let per_lot = bc::swap_per_lot_night(c, self.spec, t.side == Side::Buy, t.entry);
                t.swap_r +=
                    t.left.max(0.0) * nights * bc::per_lot_to_r(per_lot, self.spec, t.risk());
            }
        }
        t.swap_to = t.swap_to.max(until);
    }

    fn trade_row(
        &self,
        t: OpenTrade,
        exit: f64,
        exit_time: i64,
        r: f64,
        outcome: &str,
    ) -> BacktestTrade {
        let risk = t.risk();
        BacktestTrade {
            time: t.opened,
            side: t.side,
            entry: t.entry_fill,
            exit,
            stop: t.initial,
            target: t.target,
            r,
            reason: t.reason,
            outcome: outcome.into(),
            entry_time: t.entered,
            exit_time,
            lots: t.lots,
            profit: 0.0,
            mae_r: t.mae,
            mfe_r: t.mfe,
            strategy: if self.tag_trades {
                self.st.id.clone()
            } else {
                String::new()
            },
            risk,
        }
    }

    /// Walks candle `i` for the trade held, closing it when the stop, target,
    /// partials or a closing rule are reached. True when still holding after.
    fn manage(&mut self, i: usize) -> bool {
        let Some(mut t) = self.open.take() else {
            return false;
        };
        let bars = self.bars;
        let bar = &bars[i];
        self.charge_swap(&mut t, bar.time);
        let spread = assumed_spread(self.spec, t.entry);
        let slip = SLIPPAGE_OF_SPREAD * spread;
        let end = self.bar_end(i);
        let minutes = match self.m1 {
            Some(m) => minutes_in(m, &mut self.m1_at, bar.time, end),
            None => &[][..],
        };
        self.held += 1;
        let mut exit = None;
        let mut exit_time = bar.time;
        // The candle's last real price to close at, where it has ticks.
        let mut at_close = None;
        if let Some(ticks) = self.opts.ticks.and_then(|src| src.ticks(bar.time, end)) {
            self.ticked += 1;
            for tick in &ticks {
                let seg = tick_seg(t.side, tick);
                if let Some(x) = exit_on(&mut t, &seg, 0.0, 0.0, self.plan_partials.as_ref()) {
                    exit = Some(x);
                    exit_time = seg.time;
                    self.charge_swap(&mut t, seg.time);
                    break;
                }
                t.excursion(seg.close, seg.close);
                at_close = Some(seg.close);
            }
        } else if minutes.is_empty() {
            exit = exit_on(&mut t, bar, slip, spread, self.plan_partials.as_ref());
            if exit.is_none() {
                t.excursion_over(bar);
            }
        } else {
            self.walked += 1;
            for seg in minutes {
                self.charge_swap(&mut t, seg.time);
                if let Some(x) = exit_on(&mut t, seg, slip, spread, self.plan_partials.as_ref()) {
                    exit = Some(x);
                    exit_time = seg.time;
                    break;
                }
                t.excursion_over(seg);
            }
        }
        // "Close past the average": as live closes, once the candle has
        // closed: at the first real tick after it, else at its close.
        // "Close after a number of candles" likewise, at the Nth close since the fill.
        if exit.is_none()
            && self.plan_close.as_ref().is_some_and(|p| {
                super::exits::close_due(p, t.side, &bars[..=i])
                    || super::exits::time_exit_due(p, t.entered, self.tf_seconds, &bars[..=i])
            })
        {
            let after = self.fill_tick(i).map(|k| tick_seg(t.side, &k));
            let price = after
                .map(|k| k.close)
                .or(at_close)
                .unwrap_or(bar.close - t.side.sign() * slip);
            exit = Some((price, "closed_by_rule"));
            exit_time = after.map_or(end, |k| k.time);
            if exit_time == i64::MAX {
                exit_time = bar.time;
            }
            self.charge_swap(&mut t, exit_time);
        }
        if let Some((exit, outcome)) = exit {
            t.excursion(exit, exit);
            let risk = t.risk();
            let comm = self.commission_r(&t);
            let r = if risk <= 0.0 {
                0.0
            } else {
                t.part_r + t.left.max(0.0) * (exit - t.entry_fill) * t.side.sign() / risk + t.swap_r
                    - comm
            };
            let swap_r = t.swap_r;
            let trade = self.trade_row(t, exit, exit_time, r, outcome);
            let risk_pct = self.open_risk_pct.take().unwrap_or(self.st.risk_pct);
            self.closed.push(Closed {
                trade,
                risk,
                risk_pct,
                swap_r,
                commission_r: comm,
            });
            false
        } else {
            // The stop first, then the plan moves it on the bar's best
            // price, effective from the next bar (as the live stop is).
            if let Some(plan) = &self.plan_exits {
                let best = if t.side == Side::Buy {
                    bar.high
                } else {
                    bar.low
                };
                if let Some(sl) = super::exits::managed_stop(
                    plan,
                    self.spec,
                    t.side,
                    t.entry,
                    t.risk(),
                    t.atr,
                    t.stop,
                    best,
                ) {
                    t.stop = sl;
                }
                // "Trail behind the candles", once this candle has closed.
                if let Some(sl) = super::exits::channel_stop(
                    plan,
                    self.spec,
                    t.side,
                    &bars[..=i],
                    t.stop,
                    bar.close,
                ) {
                    t.stop = sl;
                }
            }
            self.open = Some(t);
            true
        }
    }

    /// Decides on candle `i` while flat, and opens the trade it plans.
    /// `open_positions` and `ceiling` are what the limit of open trades reads
    /// (a group's count across its parts). True when a trade opened.
    fn enter(
        &mut self,
        i: usize,
        markup_at: &dyn Fn(&[Bar]) -> Markup,
        open_positions: u32,
        ceiling: Option<u32>,
    ) -> bool {
        let bars = self.bars;
        let bar = &bars[i];
        let from = match self.opts.decide_on {
            0 => 0,
            n => (i + 1).saturating_sub(n.max(self.st.bars_needed())),
        };
        let window = &bars[from..=i];
        if self.st.spread_guard_k > 0.0 {
            self.observe_spread(i);
        }
        if !self.volatility_regime_ok(window) {
            *self
                .out
                .blocked
                .entry("VolatilityRegime".into())
                .or_insert(0) += 1;
            return false;
        }
        let markup = markup_at(window);
        let spec = self.spec;
        let offset = self.offset_at(bar.time);
        let Some(sig) = decide(
            &self.st,
            &Inputs {
                bars: window,
                markup: &markup,
                spec,
                server_offset: offset,
                markup_at,
            },
        ) else {
            return false;
        };
        self.out.signals += 1;
        let throttled_risk = super::correlated_risk::drawdown_throttled_risk(
            self.st.risk_pct,
            self.rolling_drawdown_r(),
            self.st.drawdown_throttle_r,
            self.st.drawdown_throttle_mult,
        );
        let mut eff_strategy = self.st.clone();
        eff_strategy.risk_pct = throttled_risk;
        let eg = &self.st;
        let reopen = if eg.open_guard_minutes > 0 || eg.gap_guard_atr > 0.0 {
            super::entry_guards::last_reopen(window, self.tf_seconds, 7 * 86_400)
        } else {
            None
        };
        let realised_vol = if eg.vol_target_pct > 0.0 || eg.tick_vol_guard_k > 0.0 {
            super::entry_guards::realised_vol(window, 100)
        } else {
            None
        };
        let vol_forecast = if eg.vol_target_pct > 0.0 {
            super::vol_model::forecast_vol(&spec.symbol, self.tf_seconds, window)
        } else {
            None
        };
        let tick_vol = if eg.vol_target_pct > 0.0 || eg.tick_vol_guard_k > 0.0 {
            self.tick_vol_at(i)
        } else {
            None
        };
        // The spread guard reads the real spread of the fill tick against the
        // real median of that hour; without ticks it has nothing to read.
        let (spread_now, spread_median) = if eg.spread_guard_k > 0.0 {
            match self.fill_tick(i) {
                Some(t) => (
                    Some(t.ask - t.bid),
                    self.spreads.median(t.time_ms.div_euclid(1000)),
                ),
                None => (None, None),
            }
        } else {
            (None, None)
        };
        let guards = Guards {
            server_seconds: bar.time + offset,
            open_positions,
            bars_since_entry: self.last_entry_index.map(|j| (i - j) as u32),
            realised_today: 0.0,
            equity: self.account,
            after_target: None,
            reduced_risk_pct: 0.0,
            minimum_overrisk: false,
            position_ceiling: ceiling,
            auto_blocked: false,
            quote: None,
            utc_seconds: Some(bar.time),
            spread_now,
            spread_median,
            reopen,
            realised_vol,
            vol_forecast,
            tick_vol,
        };
        let sized = self.st.vol_target_pct > 0.0 || self.st.vol_max_leverage > 0.0;
        match plan_markup(&eff_strategy, &sig, bar, spec, markup.atr, &guards, &markup) {
            Ok(BrokerCommand::Market {
                side,
                sl,
                tp,
                volume,
                ..
            }) => {
                self.open_risk_pct = if sized {
                    crate::execution::loss_to_stop(spec, bar.close, sl, volume)
                        .ok()
                        .map(|loss| loss / self.account * 100.0)
                } else {
                    None
                };
                let spread = assumed_spread(spec, bar.close);
                // Filled as the signal candle closes: at its close at the next
                // candle's open time, or at the first M1 open after it.
                let mut entered = bars.get(i + 1).map_or(bar.time, |b| b.time);
                let mut price = bars.get(i + 1).map_or(bar.close, |b| b.open);
                // The first real tick after the signal candle: its ask (a
                // buy) or bid (a sell) is the fill, the real spread in it.
                let first_tick = match (self.opts.ticks, i + 1 < bars.len()) {
                    (Some(src), true) => src
                        .ticks(self.bar_end(i), self.bar_end(i + 1))
                        .and_then(|t| t.first().copied()),
                    _ => None,
                };
                if let Some(tick) = first_tick {
                    if (tick_seg(side, &tick).close - sl) * side.sign() <= 0.0 {
                        *self.out.blocked.entry("GapPastStop".into()).or_insert(0) += 1;
                        return false;
                    }
                    let fill = if side == Side::Buy {
                        tick.ask
                    } else {
                        tick.bid
                    };
                    let entered = tick.time_ms.div_euclid(1000);
                    self.open = Some(OpenTrade {
                        side,
                        entry: bar.close,
                        entry_fill: fill,
                        stop: sl,
                        target: tp,
                        opened: bar.time,
                        entered,
                        reason: sig.reason.clone(),
                        initial: sl,
                        atr: markup.atr,
                        lots: volume,
                        part_r: 0.0,
                        left: 1.0,
                        taken: 0,
                        swap_r: 0.0,
                        swap_to: entered,
                        mae: 0.0,
                        mfe: 0.0,
                    });
                    self.last_entry_index = Some(i);
                    return true;
                }
                if let (Some(m), true) = (self.m1, i + 1 < bars.len()) {
                    let (from, to) = (self.bar_end(i), self.bar_end(i + 1));
                    if let Some(first) = minutes_in(m, &mut self.m1_at, from, to).first() {
                        if (first.open - sl) * side.sign() <= 0.0 {
                            *self.out.blocked.entry("GapPastStop".into()).or_insert(0) += 1;
                            return false;
                        }
                        (entered, price) = (first.time, first.open);
                    }
                } else if let Some(next_bar) = bars.get(i + 1) {
                    // B8: fill at the next candle's open on the candle-only path.
                    if (next_bar.open - sl) * side.sign() <= 0.0 {
                        *self.out.blocked.entry("GapPastStop".into()).or_insert(0) += 1;
                        return false;
                    }
                }
                self.open = Some(OpenTrade {
                    side,
                    entry: bar.close,
                    entry_fill: price + side.sign() * (1.0 + SLIPPAGE_OF_SPREAD) * spread,
                    stop: sl,
                    target: tp,
                    opened: bar.time,
                    entered,
                    reason: sig.reason.clone(),
                    initial: sl,
                    atr: markup.atr,
                    lots: volume,
                    part_r: 0.0,
                    left: 1.0,
                    taken: 0,
                    swap_r: 0.0,
                    swap_to: entered,
                    mae: 0.0,
                    mfe: 0.0,
                });
                self.last_entry_index = Some(i);
                true
            }
            Ok(_) => false,
            Err(blocked) => {
                *self.out.blocked.entry(format!("{blocked:?}")).or_insert(0) += 1;
                false
            }
        }
    }

    /// The first real tick after candle `i`, where ticks cover it.
    fn fill_tick(&self, i: usize) -> Option<super::ticks::Tick> {
        match (self.opts.ticks, i + 1 < self.bars.len()) {
            (Some(src), true) => src
                .ticks(self.bar_end(i), self.bar_end(i + 1))
                .and_then(|t| t.first().copied()),
            _ => None,
        }
    }

    /// Tick volatility over the half hour up to candle `i`'s close, where
    /// ticks cover it (the live engine reads the same half hour).
    fn tick_vol_at(&self, i: usize) -> Option<f64> {
        let src = self.opts.ticks?;
        let end = self.bar_end(i);
        let ticks = src.ticks(end - super::entry_guards::TICK_VOL_WINDOW_S, end)?;
        super::entry_guards::tick_realised_vol(&ticks, end * 1000)
    }

    /// Keeps candle `i`'s median real spread (from its ticks) for its hour.
    fn observe_spread(&mut self, i: usize) {
        let Some(src) = self.opts.ticks else { return };
        let Some(ticks) = src.ticks(self.bars[i].time, self.bar_end(i)) else {
            return;
        };
        let mut v: Vec<f64> = ticks
            .iter()
            .map(|t| t.ask - t.bid)
            .filter(|s| s.is_finite() && *s >= 0.0)
            .collect();
        if v.is_empty() {
            return;
        }
        v.sort_by(|a, b| a.total_cmp(b));
        self.spreads.record(self.bars[i].time, v[v.len() / 2]);
    }

    /// The trade still open at the last candle, marked to its close.
    fn still_open(&mut self) -> Option<BacktestTrade> {
        let mut t = self.open.take()?;
        let last = *self.bars.last()?;
        self.charge_swap(&mut t, last.time);
        let risk = t.risk();
        let r = if risk <= 0.0 {
            0.0
        } else {
            t.part_r
                + t.left.max(0.0) * (last.close - t.entry_fill) * t.side.sign() / risk
                + t.swap_r
                - self.commission_r(&t)
        };
        Some(self.trade_row(t, last.close, last.time, r, "open"))
    }

    fn finish(mut self) -> (Backtest, Vec<Closed>, Option<BacktestTrade>, [usize; 3]) {
        let open = self.still_open();
        let counts = [self.held, self.walked, self.ticked];
        let mut out = std::mem::take(&mut self.out);
        totals(
            &mut out,
            &self.closed,
            open.clone(),
            self.half,
            &self.st.session,
            self.spec,
            self.st.risk_pct,
            self.account,
            self.opts,
        );
        mark_quality(&mut out, self.opts, self.m1.is_some(), counts);
        (out, self.closed, open, counts)
    }
}

/// Every total of a result from its closed trades in the order they closed
/// (then the one still open): counts, R, the curve and drawdown, the halves,
/// costs, the session split, the money pass and the listed trades.
#[allow(clippy::too_many_arguments)]
fn totals(
    out: &mut Backtest,
    closed: &[Closed],
    open: Option<BacktestTrade>,
    half: i64,
    session: &Session,
    spec: &SymbolSpec,
    risk_pct: f64,
    account: f64,
    opts: &BacktestOptions,
) {
    let max_trades = if opts.max_trades == 0 {
        DEFAULT_MAX_TRADES
    } else {
        opts.max_trades
    };
    let (mut equity_r, mut peak_r) = (0.0f64, 0.0f64);
    let mut by_open: Vec<(i64, f64)> = Vec::with_capacity(closed.len());
    let mut money_trades = Vec::with_capacity(closed.len());
    for c in closed {
        let r = c.trade.r;
        out.swap_r += c.swap_r;
        out.commission_r += c.commission_r;
        equity_r += r;
        peak_r = peak_r.max(equity_r);
        out.max_drawdown_r = out.max_drawdown_r.max(peak_r - equity_r);
        out.trades += 1;
        if r > BREAKEVEN_R {
            out.wins += 1;
        } else if r < -BREAKEVEN_R {
            out.losses += 1;
        } else {
            out.breakeven += 1;
        }
        out.total_r += r;
        out.curve.push(out.total_r);
        out.exit_times.push(c.trade.exit_time);
        if r >= 0.0 {
            out.gross_win_r += r;
        } else {
            out.gross_loss_r -= r;
        }
        if c.trade.time < half {
            out.first_half_trades += 1;
            out.first_half_r += r;
        } else {
            out.second_half_trades += 1;
            out.second_half_r += r;
        }
        by_open.push((c.trade.time, r));
        money_trades.push(super::backtest_money::ClosedTrade {
            entered: c.trade.entry_time,
            exited: c.trade.exit_time,
            r,
            risk: c.risk,
            risk_pct: c.risk_pct,
        });
    }
    out.by_session = super::backtest_sessions::split(&by_open, BREAKEVEN_R, session);
    out.money = match opts.to_account {
        Some(rate) => super::backtest_money::money_with(
            &money_trades,
            spec,
            risk_pct,
            account,
            opts.compounding,
            rate.0,
        ),
        None => {
            super::backtest_money::money(&money_trades, spec, risk_pct, account, opts.compounding)
        }
    };
    // The listed trades: the closed ones in order (then the one still open),
    // with the lots and money the money pass gave each.
    out.sample = closed
        .iter()
        .take(max_trades)
        .zip(
            out.money
                .trade_lots
                .iter()
                .zip(out.money.trade_profit.iter()),
        )
        .map(|(c, (lots, profit))| BacktestTrade {
            lots: *lots,
            profit: *profit,
            ..c.trade.clone()
        })
        .collect();
    out.trades_listed_all = closed.len() <= max_trades;
    if let Some(t) = open {
        if out.sample.len() < max_trades {
            out.sample.push(t);
        }
    }
}

/// `data_quality` and `data_note` from how many held candles (`[held,
/// walked, ticked]`) M1 candles and ticks covered.
fn mark_quality(
    out: &mut Backtest,
    opts: &BacktestOptions,
    has_m1: bool,
    [held, walked, ticked]: [usize; 3],
) {
    let asked_ticks = opts.ticks.is_some();
    out.data_quality = if asked_ticks && ticked * 10 >= held * 9 {
        "ticks"
    } else if has_m1 && (walked + ticked) * 10 >= held * 9 {
        "m1"
    } else {
        "bars"
    }
    .into();
    if asked_ticks && ticked * 10 < held * 9 {
        out.data_note = format!(
            "Ticks covered {} of the {} candles trades were held over; {} were walked on M1 candles and {} read as whole candles.",
            ticked,
            held,
            walked,
            held - ticked - walked
        );
    } else if !asked_ticks && has_m1 && walked * 10 < held * 9 {
        out.data_note = format!(
            "M1 candles covered {} of the {} candles trades were held over; the rest were read as whole candles.",
            walked, held
        );
    }
}

/// [`backtest`] with commission and swap ([`BacktestOptions::costs`]). Lots
/// are sized from the nominal account at the strategy's risk %; costs are
/// charged in money per lot and turned into R on the planned risk, so they
/// do not depend on the account. Commission is charged on the way in and out
/// on the whole size; swap at each server-day rollover the position is held
/// across, on the share still open (see `backtest_costs::swap_nights`).
///
/// With M1 candles ([`BacktestOptions::m1`]) the order inside a candle is
/// known: the entry fills at the open of the first M1 candle after the
/// signal candle (plus the spread and slippage; a trade whose stop that open
/// is already beyond is skipped as `GapPastStop`), and each held candle is
/// walked minute by minute, so the stop or target reached first decides,
/// and a gap fills at the first minute's open beyond the level. A candle
/// with no M1 candles is read whole, as without them. The R unit stays the
/// planned entry (the signal candle's close) to the initial stop.
/// `data_quality` is "m1" when M1 candles covered at least 90% of the held
/// candles, otherwise "bars" with a `data_note`.
///
/// With real ticks ([`BacktestOptions::ticks`]) the entry fills at the ask
/// (a buy) or bid (a sell) of the first tick after the signal candle: the
/// real spread, no assumed spread and no added slippage (skipped as
/// `GapPastStop` when that tick's closing side is already beyond the stop).
/// Each held candle the ticks cover is walked tick by tick on the closing
/// side (bid for a buy, ask for a sell): the first tick at or beyond the
/// stop closes it at that tick's price (a gap fills where price was), and
/// the first at or beyond the target at the target (a limit). A candle the
/// ticks do not cover falls back to its M1 candles, then to the whole
/// candle. `data_quality` is "ticks" when ticks covered at least 90% of the
/// held candles; otherwise "m1" or "bars", and `data_note` says how many
/// candles each covered.
#[allow(clippy::too_many_arguments)]
pub fn backtest_with(
    st: &Strategy,
    symbol: &str,
    timeframe: &str,
    bars: &[Bar],
    spec: &SymbolSpec,
    markup_at: impl Fn(&[Bar]) -> Markup,
    server_offset: i64,
    warmup: usize,
    opts: &BacktestOptions,
) -> Backtest {
    let mut rep = Replay::new(
        st,
        symbol,
        timeframe,
        bars,
        spec,
        server_offset,
        warmup,
        opts,
    );
    if bars.len() <= warmup.saturating_add(2) {
        return rep.out;
    }
    for i in warmup..bars.len() {
        if rep.manage(i) {
            continue;
        }
        rep.enter(i, &markup_at, 0, None);
    }
    rep.finish().0
}

/// Several strategies replayed together on one account (B2: a strategy's
/// session copies): the result of all of them as one, and of each part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct GroupBacktest {
    /// All the parts' trades as one account: totals, curves, money, sessions.
    /// Each listed trade names its part in `strategy`.
    pub combined: Backtest,
    /// Each part as it traded inside the group (entries the shared limit
    /// refused count as `MaxPositions` in its `blocked`).
    pub parts: Vec<Backtest>,
    /// The most trades open at once across the parts.
    pub max_positions: u32,
    /// The most that were open at once in the replay (never above the limit).
    pub peak_open: u32,
}

/// [`backtest_with`] for several strategies on one account. Every candle,
/// each part first walks the trade it holds; then, in order, each flat part
/// decides, and an entry is refused (`MaxPositions`) when `max_positions`
/// trades are already open across the parts. Each part holds at most one
/// trade, as in [`backtest_with`]. The combined result counts every part's
/// closed trades in the order they closed, with the money pass sizing each
/// at its own strategy's risk %; its session split is read against
/// `session` (the original's hours).
#[allow(clippy::too_many_arguments)]
pub fn backtest_group(
    sts: &[Strategy],
    max_positions: u32,
    session: &Session,
    symbol: &str,
    timeframe: &str,
    bars: &[Bar],
    spec: &SymbolSpec,
    markup_at: impl Fn(&[Bar]) -> Markup,
    server_offset: i64,
    warmup: usize,
    opts: &BacktestOptions,
) -> GroupBacktest {
    let cap = max_positions.max(1);
    let mut reps: Vec<Replay> = sts
        .iter()
        .map(|st| {
            let mut r = Replay::new(
                st,
                symbol,
                timeframe,
                bars,
                spec,
                server_offset,
                warmup,
                opts,
            );
            r.tag_trades = true;
            r
        })
        .collect();
    let mut out = GroupBacktest {
        max_positions: cap,
        ..Default::default()
    };
    let first = reps.first().map(|r| (r.half, r.account));
    let mut combined = Backtest {
        id: sts
            .iter()
            .map(|s| s.id.as_str())
            .collect::<Vec<_>>()
            .join("+"),
        symbol: symbol.into(),
        timeframe: timeframe.into(),
        bars: bars.len(),
        after_costs: true,
        from: bars.first().map(|b| b.time).unwrap_or(0),
        to: bars.last().map(|b| b.time).unwrap_or(0),
        costs: opts.costs.clone(),
        data_quality: "bars".into(),
        ..Default::default()
    };
    if bars.len() > warmup.saturating_add(2) {
        for i in warmup..bars.len() {
            let holding: Vec<bool> = reps.iter_mut().map(|r| r.manage(i)).collect();
            let mut open = holding.iter().filter(|h| **h).count() as u32;
            for (r, held) in reps.iter_mut().zip(holding) {
                if !held && r.enter(i, &markup_at, open, Some(cap)) {
                    open += 1;
                }
            }
            out.peak_open = out.peak_open.max(open);
        }
    }
    let mut closed: Vec<Closed> = Vec::new();
    let mut opens = Vec::new();
    let mut counts = [0usize; 3];
    for r in reps {
        let (part, mut c, open, n) = r.finish();
        for (k, b) in part.blocked.iter() {
            *combined.blocked.entry(k.clone()).or_insert(0) += b;
        }
        combined.signals += part.signals;
        for (sum, n) in counts.iter_mut().zip(n) {
            *sum += n;
        }
        closed.append(&mut c);
        opens.extend(open);
        out.parts.push(part);
    }
    closed.sort_by_key(|c| (c.trade.exit_time, c.trade.entry_time));
    let (half, account) = first.unwrap_or((0, 10_000.0));
    let risk_pct = sts.first().map_or(0.5, |s| s.risk_pct);
    // The open trades go last; `totals` lists at most one, so list them here.
    totals(
        &mut combined,
        &closed,
        None,
        half,
        session,
        spec,
        risk_pct,
        account,
        opts,
    );
    let max_trades = if opts.max_trades == 0 {
        DEFAULT_MAX_TRADES
    } else {
        opts.max_trades
    };
    for t in opens {
        if combined.sample.len() < max_trades {
            combined.sample.push(t);
        }
    }
    mark_quality(
        &mut combined,
        opts,
        opts.m1.is_some_and(|m| !m.is_empty()),
        counts,
    );
    if sts.iter().any(super::live_flow::uses_flow) {
        combined.flow_note = super::live_flow::ESTIMATED_NOTE.into();
    }
    out.combined = combined;
    out
}

/// Volatility-regime filter shared by live execution and backtests: true when the current bar's
/// 14-bar ATR percentile over the last 100 bars sits inside `[min_atr_percentile, max_atr_percentile]`.
pub fn volatility_regime_ok(st: &Strategy, window: &[Bar]) -> bool {
    let min_p = st.min_atr_percentile;
    let max_p = st.max_atr_percentile;
    if min_p <= 0.0 && max_p <= 0.0 {
        return true;
    }
    if window.len() < 16 {
        return true;
    }
    let start = window.len().saturating_sub(100);
    let mut trs = Vec::with_capacity(window.len() - start);
    for k in (start + 1)..window.len() {
        let prev_c = window[k - 1].close;
        let b = &window[k];
        let tr = (b.high - b.low)
            .max((b.high - prev_c).abs())
            .max((b.low - prev_c).abs());
        trs.push(tr);
    }
    if trs.len() < 14 {
        return true;
    }
    // O(N) sliding window for 14-bar ATR.
    let mut sum: f64 = trs[..14].iter().sum();
    let mut rolling = Vec::with_capacity(trs.len() - 13);
    rolling.push(sum / 14.0);
    for idx in 14..trs.len() {
        sum += trs[idx] - trs[idx - 14];
        rolling.push(sum / 14.0);
    }
    let cur = *rolling.last().unwrap_or(&0.0);
    let below = rolling.iter().filter(|&&v| v <= cur).count();
    let pct = (below as f64 / rolling.len() as f64) * 100.0;
    if min_p > 0.0 && pct < min_p {
        return false;
    }
    if max_p > 0.0 && pct > max_p {
        return false;
    }
    true
}

/// Current peak-to-trough rolling drawdown in R from chronological closed-position PnLs.
pub fn rolling_drawdown_r_from_pnls(pnls: &[f64], unit_risk: f64) -> f64 {
    if !(unit_risk.is_finite() && unit_risk > 0.0) {
        return 0.0;
    }
    let mut eq = 0.0_f64;
    let mut peak = 0.0_f64;
    for &pnl in pnls {
        eq += pnl / unit_risk;
        if eq > peak {
            peak = eq;
        }
    }
    (peak - eq).max(0.0)
}

#[cfg(test)]
#[path = "strategy_spec_tests.rs"]
mod tests;
