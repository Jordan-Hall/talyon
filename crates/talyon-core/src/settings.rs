//! Engine settings: transport, symbols, risk cap and the automation rules.
//! Everything has a serde default so a partial JSON body from the app is valid.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TransportConfig {
    Bridge {
        url: String,
        #[serde(default)]
        token: String,
    },
    Sim,
    /// Native account synchronization with a locally observed login profile.
    /// Requires the `mt5-native-transport` build feature.
    Mt5Native {
        address: String,
        login: u64,
        #[serde(default)]
        password: String,
        #[serde(default = "default_client_build")]
        client_build: u16,
        #[serde(default)]
        login_profile_path: String,
        #[serde(default)]
        server: String,
    },
    /// MetaQuotes web-terminal WebSocket.
    WebTerm {
        login: u64,
        #[serde(default)]
        password: String,
        server: String,
    },
}

fn default_client_build() -> u16 {
    6182
}

/// Native MT5 is the default because it is the connection that places
/// trades; the web terminal is read-only and cannot place trades yet.
impl Default for TransportConfig {
    fn default() -> Self {
        TransportConfig::Mt5Native {
            address: String::new(),
            login: 0,
            password: String::new(),
            client_build: default_client_build(),
            login_profile_path: String::new(),
            server: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "unit", content = "value", rename_all = "snake_case")]
pub enum Trigger {
    Pips(f64),
    Cash(f64),
}

impl Default for Trigger {
    fn default() -> Self {
        Trigger::Pips(20.0)
    }
}

impl Trigger {
    pub fn value(self) -> f64 {
        match self {
            Trigger::Pips(v) | Trigger::Cash(v) => v,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BreakevenRule {
    pub enabled: bool,
    pub trigger: Trigger,
    /// Pips beyond the entry the stop is placed at once breakeven fires.
    pub lock_pips: f64,
}

impl Default for BreakevenRule {
    fn default() -> Self {
        Self {
            enabled: false,
            trigger: Trigger::Pips(20.0),
            lock_pips: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrailingRule {
    pub enabled: bool,
    pub activate_after: Trigger,
    pub distance_pips: f64,
    /// Minimum improvement before the stop is moved again.
    pub step_pips: f64,
}

impl Default for TrailingRule {
    fn default() -> Self {
        Self {
            enabled: false,
            activate_after: Trigger::Pips(30.0),
            distance_pips: 20.0,
            step_pips: 5.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum LayerMode {
    /// "Add on pullbacks (against the move)": limit orders every
    /// `spacing_pips` back from price, which fill only as the trade goes
    /// against the root position (averaging into a drawdown).
    Pips { spacing_pips: f64 },
    /// "Add on pullbacks (against the move)", at support/resistance levels.
    Levels { min_gap_pips: f64 },
    /// "Add with the trade": a market add each time price is `step_r` R (the
    /// root's initial risk) beyond the previous fill, at most `max_adds`
    /// times, only once the root's stop is at breakeven or better when
    /// `require_protected`. Every leg's stop moves so the whole basket can
    /// never lose more than the root's original risk; an add the broker's
    /// stop distance does not allow is not placed. See
    /// `rules::layering::add_with_trade`.
    WithTrade {
        #[serde(default = "one")]
        step_r: f64,
        #[serde(default = "two_adds")]
        max_adds: u32,
        #[serde(default = "yes")]
        require_protected: bool,
        /// Profit-locked adds (`rules::layering::WithTrade::lock_r`): None,
        /// the default, is the rule as it always was.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lock_r: Option<f64>,
    },
}
fn one() -> f64 {
    1.0
}
fn two_adds() -> u32 {
    2
}
fn yes() -> bool {
    true
}

impl Default for LayerMode {
    fn default() -> Self {
        LayerMode::Pips { spacing_pips: 20.0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "rule", content = "factor", rename_all = "snake_case")]
pub enum LotRule {
    Same,
    Scale(f64),
}

impl Default for LotRule {
    fn default() -> Self {
        LotRule::Same
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "pips", rename_all = "snake_case")]
pub enum SlMode {
    /// Every layer inherits the root position's stop.
    Shared,
    /// Each layer gets its own stop this many pips from its entry.
    PerLayer(f64),
}

impl Default for SlMode {
    fn default() -> Self {
        SlMode::Shared
    }
}

fn is_default_layer_scope(scope: &talyon_positions::LayerScope) -> bool {
    *scope == talyon_positions::LayerScope::default()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayeringRule {
    pub enabled: bool,
    pub mode: LayerMode,
    pub count: u32,
    pub lot_rule: LotRule,
    pub sl_mode: SlMode,
    /// Take-profit for each layer in pips from its entry; `None` inherits the root's TP.
    pub tp_pips: Option<f64>,
    /// Which positions may be auto-layered. Defaults to `SignalsAndStrategies` so
    /// manual trades are never unexpectedly auto-scaled unless explicitly opted in.
    #[serde(default, skip_serializing_if = "is_default_layer_scope")]
    pub scope: talyon_positions::LayerScope,
}

impl Default for LayeringRule {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: LayerMode::default(),
            count: 2,
            lot_rule: LotRule::Same,
            sl_mode: SlMode::Shared,
            tp_pips: None,
            scope: talyon_positions::LayerScope::default(),
        }
    }
}

/// What automatic entries do for the rest of the day once the target is banked.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AfterTarget {
    /// No more automatic entries today.
    Stop,
    /// Keep trading, but at `reduced_risk_pct` per trade.
    Reduce,
    /// Carry on unchanged.
    Continue,
}

impl Default for AfterTarget {
    fn default() -> Self {
        AfterTarget::Stop
    }
}

/// Bank the day once equity is up by `target_pct` of the day's starting equity.
///
/// The gain counts open profit, so it is what the day is worth if everything
/// closed at the current price. A trade carried over midnight counts only what
/// it makes after the day's first read, never yesterday's open profit. Once it latches — and it stays latched for the
/// broker day even if price gives some back — every open position's stop is
/// pulled up to whichever is tighter: a close trail, or the price that locks
/// that position's share of the target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DailyTargetRule {
    pub enabled: bool,
    /// Target as a percentage of the day's starting equity.
    pub target_pct: f64,
    /// What new automatic entries do afterwards.
    pub mode: AfterTarget,
    /// Risk per automatic trade under `Reduce`, as % of equity.
    pub reduced_risk_pct: f64,
    /// How far behind price the stop is held, as a percentage of the price.
    ///
    /// A percentage rather than pips because this rule is account-wide and a
    /// pip is not: on BTC at 76,000 a pip is 1.0, on gold at 4,300 it is 0.1,
    /// so a shared "10 pips" is a $10 stop on one and a $1 stop on the other.
    /// Both are inside the noise. A percentage means the same thing on every
    /// instrument.
    pub trail_pct: f64,
    /// Minimum improvement before that stop is moved again, same units.
    pub step_pct: f64,
    /// Lock at least this position's share of the target, when it can.
    pub lock_target: bool,
}

impl Default for DailyTargetRule {
    fn default() -> Self {
        Self {
            enabled: false,
            target_pct: 2.0,
            mode: AfterTarget::Stop,
            reduced_risk_pct: 0.25,
            trail_pct: 0.25,
            step_pct: 0.05,
            lock_target: true,
        }
    }
}

/// Close all when in profit: once the open positions in scope are up by the
/// target together (net of swap and commission), close them all. Off by
/// default, like every protection. A zero target is unused; with both set,
/// whichever is reached first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CloseInProfitRule {
    pub enabled: bool,
    /// Target in the account currency; 0 = unused.
    pub target_cash: f64,
    /// Target as a percentage of equity; 0 = unused.
    pub target_pct: f64,
    /// One symbol, or empty for every open position.
    pub symbol: String,
}

/// Opt-in live AI trade supervision and correlated portfolio heat guard.
///
/// Off by default for safety: no AI exit action or portfolio heat block runs
/// unless the trader explicitly enables it. Even when enabled, AI Dynamic Exit
/// is strictly gated by the model's evidence (`crate::evidence`), its own candle length and the
/// symbol's post-settlement `LiveDriftGuard` (`!= DemotedWait`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiManagementRule {
    /// Master opt-in switch for bar-close AI Dynamic Exit supervision. Off by default.
    pub enabled: bool,
    /// When `false` (default), AI Dynamic Exit emits advisory alerts only and sends
    /// zero broker mutations. Set `true` (with the engine armed) to allow monotonic
    /// SL tightening, partial take-profit, runner extension, or regime-flip exits.
    pub allow_broker_mutations: bool,
    /// Minimum closed-bar timeframe on which AI Dynamic Exit evaluates (default `"M15"`).
    pub min_timeframe: String,
    /// Opt-in quadratic correlated portfolio heat check (`PortfolioRiskAllocator`)
    /// during entry admission. Off by default.
    pub enforce_portfolio_heat_cap: bool,
    /// Maximum correlated portfolio heat (`sqrt(w^T Sigma w)`) in % of equity when
    /// `enforce_portfolio_heat_cap` is enabled (`0.0` uses the equity-tier default).
    pub max_portfolio_heat_pct: f64,
}

impl Default for AiManagementRule {
    fn default() -> Self {
        Self {
            enabled: false,
            allow_broker_mutations: false,
            min_timeframe: "M15".into(),
            enforce_portfolio_heat_cap: false,
            max_portfolio_heat_pct: 4.0,
        }
    }
}

impl AiManagementRule {
    pub fn parsed_min_tf(&self) -> crate::timeframe::Timeframe {
        crate::timeframe::Timeframe::parse(&self.min_timeframe)
            .unwrap_or(crate::timeframe::Timeframe::M15)
    }

    pub fn validate(&self) -> Result<(), String> {
        if !(0.0..=100.0).contains(&self.max_portfolio_heat_pct)
            || !self.max_portfolio_heat_pct.is_finite()
        {
            return Err("ai_management.max_portfolio_heat_pct must be between 0 and 100".into());
        }
        if crate::timeframe::Timeframe::parse(&self.min_timeframe).is_none() {
            return Err(format!(
                "ai_management.min_timeframe '{}' is not a valid timeframe",
                self.min_timeframe
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SymbolRules {
    pub breakeven: BreakevenRule,
    pub trailing: TrailingRule,
    pub layering: LayeringRule,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub transport: TransportConfig,
    pub symbols: Vec<String>,
    /// Quote/watchlist-only symbols (auto-added when traded on MT5 or picked on
    /// the Markets page). Feeds quote streaming and watchlists, never empty-market
    /// strategies, channels, protections, or the admission cap.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub watch_symbols: Vec<String>,
    /// Tickets the owner merged to act as one trade on every screen. Nothing
    /// trades by this: channels and strategies still own their own tickets.
    /// Always written, even empty: the account's cloud copy is laid over what
    /// a device has, and a missing list would never clear a split elsewhere.
    pub trade_groups: Vec<Vec<i64>>,
    /// Account-wide cap on simultaneously reserved cash risk, as % of equity.
    /// Zero turns it off, the default since 3 Oct: no account protection is
    /// on unless the owner turns it on.
    pub account_risk_cap_pct: f64,
    /// S7: Correlated asset-group cap on open risk (e.g. XAUUSD+EURUSD+GBPUSD), as % of equity.
    /// Zero turns it off.
    #[serde(default)]
    pub correlated_exposure_cap_pct: f64,
    /// Net currency exposure cap: each position split into its two legs
    /// (long EURUSD = long EUR, short USD), risk to stop summed per currency;
    /// an entry that pushes any currency's net past this % of equity is
    /// refused. Zero turns it off, the default.
    #[serde(default)]
    pub currency_exposure_cap_pct: f64,
    /// Account leverage cap: gross notional of open positions plus the new
    /// entry at most this many times equity. Zero turns it off, the default.
    #[serde(default)]
    pub account_max_leverage: f64,
    /// Hard cash ceiling on any single new trade's stop-loss risk in account
    /// currency (e.g., 5.50 USD on a $100 account). Zero turns it off.
    #[serde(default)]
    pub max_trade_risk_cash: f64,
    /// The same ceiling as a share of equity: a new trade whose stop would
    /// lose more than this % is refused, even at the broker's smallest lot,
    /// which the percentage sizing otherwise allows. Zero turns it off.
    #[serde(default)]
    pub max_trade_risk_pct: f64,
    /// No new signal entries once equity is this % below where the day
    /// started. Zero turns it off, which is the default.
    pub signal_daily_loss_pct: f64,
    /// A deliberate override of the position and risk ceilings above, for an
    /// owner who wants more concurrent exposure than the defaults allow. Off
    /// unless turned on, and it only ever raises a limit, never lowers one.
    #[serde(default)]
    pub risk_override: crate::rules::override_limits::RiskOverride,
    /// Take losing signal channels off auto automatically, from their live
    /// record. Off unless turned on; a held channel still notifies, never goes
    /// silent, and returns to auto on its own when its numbers recover.
    #[serde(default)]
    pub auto_cull: crate::signals::standing::AutoCullPolicy,
    /// Refuse to auto-run a strategy that has not proven itself out of sample in
    /// a walk-forward backtest. Off by default; when on, a strategy with no
    /// evidence, a weak holdout, or a big train-to-holdout drop can still be run
    /// by hand but will not open on its own.
    #[serde(default)]
    pub admission: crate::research::evidence::AdmissionPolicy,
    /// Live vs backtest drift monitor: a strategy on auto whose live closed
    /// trades fall below its backtest's confidence band is stepped down to
    /// Alert, with the reason. Off by default.
    #[serde(default)]
    pub drift_monitor: crate::rules::drift::DriftPolicy,
    /// Stop entering around a high-impact release. Off by default; a release
    /// widens the spread and gaps the book, so an entry placed into one is not
    /// the trade that was modelled.
    #[serde(default)]
    pub news_blackout: crate::calendar::BlackoutPolicy,
    /// Refuse entries when the last snapshot is older than this. Always on:
    /// only the threshold moves, within `STALE_MS_RANGE`.
    pub max_stale_ms: u64,
    /// Refuse entries when the symbol's last quote is older than this (a
    /// healthy bridge with a frozen feed must not look tradeable). Always on:
    /// an order sized and stopped on a frozen price is not the trade on
    /// screen. Only the threshold moves, within `QUOTE_AGE_MS_RANGE`.
    pub max_quote_age_ms: u64,
    /// Refuse an entry that would leave a buy and a sell open on the same
    /// symbol at once. Off by default, because holding both directions is
    /// ordinary and sometimes deliberate. Turn it on for an account whose
    /// broker forbids hedging — a Vantage account carrying an equity bonus is
    /// the case this exists for, where the second direction is simply rejected
    /// (or nets off) and the desk should not have opened it.
    #[serde(default)]
    pub forbid_hedging: bool,
    /// Hold a buy and a sell on the same symbol at once. Off: an entry
    /// against an open trade is refused, and a signal against one waits for
    /// the owner to close the open trade and place it, or to skip it, even on
    /// Auto (owner's rule, 30 Sep). Off by default: that rule was a specific
    /// instruction and outlives the 3 Oct "protections start off" change.
    #[serde(default)]
    pub allow_hedging: bool,
    /// Snapshot poll cadence for pull transports.
    pub poll_ms: u64,
    pub default_rules: SymbolRules,
    pub rules: HashMap<String, SymbolRules>,
    /// Bank the day once it is up by a set amount. Account-wide, not per symbol.
    pub daily_target: DailyTargetRule,
    /// Close every open position in scope once they are up by a target together.
    #[serde(default)]
    pub close_in_profit: CloseInProfitRule,
    /// Smart Reversal Protection default for manual trades, signals & strategies
    /// (can be overridden per strategy, per signal channel, or per open trade).
    #[serde(default)]
    pub reversal_guard: crate::rules::reversal_guard::ReversalGuardRule,
    /// The signal channels this engine reads, and how each one is traded.
    /// Empty means the feature is idle: nothing is read and nothing is placed.
    #[serde(default)]
    pub signal_channels: Vec<crate::signals::ChannelConfig>,
    /// Let a signal trade exceed the account risk cap when its single leg is
    /// at the broker minimum lot. For a small account where one minimum-lot
    /// trade already exceeds the cap, this is what makes signals fill at all.
    /// It never keeps extra layers: the plan trims a basket to what the budget
    /// affords, down to one leg, so the exposure per signal is bounded to one
    /// minimum lot.
    #[serde(default)]
    pub signals_ignore_risk_cap: bool,
    /// Keep every relayer layer of a signal at minimum lot even when the
    /// budget only affords one. With it on, one post can become several
    /// minimum-lot legs and a large share of a small account (17 Sep: four
    /// legs, a fifth of the balance). On by default since 3 Oct (protections
    /// start off); off trims a basket to what its budget affords.
    #[serde(default)]
    pub signals_keep_all_layers: bool,
    /// The broker's own market depth (MT5 native only) for the order-flow
    /// ladder. Off: non-empty books are not yet verified against a live
    /// broker (see `broker_depth`).
    pub broker_depth: bool,
    /// Automatic entries. Several may run at once; each carries its own guards.
    pub strategies: Vec<crate::rules::strategy::Strategy>,
    /// "Use the account's Trade management for all strategies": every
    /// strategy is run as if set to the account's (house breakeven,
    /// trailing and layering per symbol), whatever its own choice. Off by
    /// default; turning it off again gives each strategy back its own choice.
    pub strategies_use_account_management: bool,
    /// The folder of the real-tick store (day files, see `rules::ticks`).
    /// Empty, the default: none, and the detailed backtest walks M1 candles
    /// as before. Set and holding days for the market tested, the backtest
    /// walks those days tick by tick ("Real ticks").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tick_store: String,
    /// Keep the ticks the desk streams in `tick_store`, a day file for each
    /// whole day recorded. Off by default; nothing is written without a store.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub record_ticks: bool,
    /// Markup defaults used by /markup when the caller does not override.
    pub markup: MarkupConfig,
    /// Prop-firm drawdown & compliance guardian (off by default until a preset is enabled).
    #[serde(default)]
    pub prop_guard: talyon_propguard::PropRuleSet,
    /// Saved 1-tap execution presets (risk mode, SL/TP, OCO, pending invalidation).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub execution_presets: Vec<talyon_sizing::ExecutionPreset>,
    /// Multi-account trade copier follower rules.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copier_rules: Vec<talyon_copier::FollowerRule>,
    /// Multi-tenant Brand-Managed + User BYOK market-data provider keys (Brand > BYOK > 0-key fallback).
    #[serde(default)]
    pub data_providers: crate::data_providers::DataProviderKeysConfig,
    /// Opt-in live AI Dynamic Exit supervision & correlated portfolio heat guard (off by default).
    #[serde(default)]
    pub ai_management: AiManagementRule,
}

pub use crate::markup::config::MarkupConfig;

/// The stale-price checks cannot be switched off, only tuned within these.
pub const QUOTE_AGE_MS_RANGE: std::ops::RangeInclusive<u64> = 5_000..=300_000;
pub const STALE_MS_RANGE: std::ops::RangeInclusive<u64> = 1_000..=60_000;

/// Ledger flag: saved settings were checked once for protections that were
/// on only because they were the old default.
pub const PROTECTION_DEFAULTS_KEY: &str = "protection_defaults_2026_10_03";

/// The markets a new account starts with: FX majors, indices, BTC and ETH
/// (web `trading/markets.ts`, Android `DefaultMarkets`). Only a default: saved
/// settings keep whatever the member chose.
pub const DEFAULT_MARKETS: &[&str] = &[
    "EURUSD", "GBPUSD", "USDJPY", "AUDUSD", "USDCAD", "USDCHF", "NZDUSD", "SP500", "NAS100",
    "GER40", "BTCUSD", "ETHUSD",
];

impl Default for Settings {
    fn default() -> Self {
        Self {
            transport: TransportConfig::default(),
            symbols: DEFAULT_MARKETS.iter().map(|s| s.to_string()).collect(),
            trade_groups: Vec::new(),
            watch_symbols: vec![
                "XAUUSD".into(),
                "XAGUSD".into(),
                "GBPJPY".into(),
                "US30".into(),
                "USOIL".into(),
            ],
            signal_channels: Vec::new(),
            signals_ignore_risk_cap: true,
            signals_keep_all_layers: true,
            broker_depth: false,
            account_risk_cap_pct: 0.0,
            correlated_exposure_cap_pct: 0.0,
            currency_exposure_cap_pct: 0.0,
            account_max_leverage: 0.0,
            max_trade_risk_cash: 0.0,
            max_trade_risk_pct: 0.0,
            signal_daily_loss_pct: 0.0,
            risk_override: Default::default(),
            auto_cull: Default::default(),
            admission: Default::default(),
            drift_monitor: Default::default(),
            news_blackout: Default::default(),
            max_stale_ms: 5_000,
            max_quote_age_ms: 60_000,
            forbid_hedging: false,
            allow_hedging: false,
            poll_ms: 200,
            default_rules: SymbolRules::default(),
            rules: HashMap::new(),
            daily_target: DailyTargetRule::default(),
            close_in_profit: CloseInProfitRule::default(),
            reversal_guard: crate::rules::reversal_guard::ReversalGuardRule::default(),
            strategies: Vec::new(),
            strategies_use_account_management: false,
            tick_store: String::new(),
            record_ticks: false,
            markup: MarkupConfig::default(),
            prop_guard: talyon_propguard::PropRuleSet::default(),
            execution_presets: Vec::new(),
            copier_rules: Vec::new(),
            data_providers: crate::data_providers::DataProviderKeysConfig::default(),
            ai_management: AiManagementRule::default(),
        }
    }
}

impl Settings {
    pub fn rules_for(&self, symbol: &str) -> &SymbolRules {
        self.rules.get(symbol).unwrap_or(&self.default_rules)
    }

    /// Fill in what a caller left blank. A signal channel with no default symbol
    /// is the one clobbering that has broken signals before: these channels post
    /// gold shorthand that never names the instrument, so a blank symbol makes
    /// the parser drop every message as "no symbol". Any writer that leaves it
    /// empty — the app round-tripping settings, an old config reloaded — now
    /// lands on gold rather than on silence. A channel that trades something else
    /// still says so in its own config or in the message itself.
    pub fn normalize(&mut self) {
        self.prop_guard.settle();
        for c in self.signal_channels.iter_mut() {
            if c.default_symbol.trim().is_empty() {
                c.default_symbol = "XAUUSD".into();
            }
        }
    }

    /// Protections still holding their old default move to the new one
    /// (off), once per ledger. The owner, 3 Oct: "no account protection
    /// turned on by default". A value anyone chose differently stays theirs.
    /// Returns the keys that moved, for the log.
    pub fn retire_old_protection_defaults(&mut self) -> Vec<&'static str> {
        let mut moved = Vec::new();
        if (self.account_risk_cap_pct - 10.0).abs() < 1e-9 {
            self.account_risk_cap_pct = 0.0;
            moved.push("account_risk_cap_pct");
        }
        if (self.signal_daily_loss_pct - 10.0).abs() < 1e-9 {
            self.signal_daily_loss_pct = 0.0;
            moved.push("signal_daily_loss_pct");
        }
        if !self.signals_keep_all_layers {
            self.signals_keep_all_layers = true;
            moved.push("signals_keep_all_layers");
        }
        moved
    }

    /// Settings saved before the bounds existed may sit outside them; at
    /// startup they are brought into range rather than refusing to start a
    /// phone engine nobody reads the logs of. Requests are still validated.
    /// Returns what moved.
    pub fn clamp_saved_thresholds(&mut self) -> Vec<&'static str> {
        let mut moved = Vec::new();
        let q = self
            .max_quote_age_ms
            .clamp(*QUOTE_AGE_MS_RANGE.start(), *QUOTE_AGE_MS_RANGE.end());
        if q != self.max_quote_age_ms {
            self.max_quote_age_ms = q;
            moved.push("max_quote_age_ms");
        }
        let s = self
            .max_stale_ms
            .clamp(*STALE_MS_RANGE.start(), *STALE_MS_RANGE.end());
        if s != self.max_stale_ms {
            self.max_stale_ms = s;
            moved.push("max_stale_ms");
        }
        if !(0.0..=100.0).contains(&self.signal_daily_loss_pct) {
            self.signal_daily_loss_pct = if self.signal_daily_loss_pct.is_finite() {
                self.signal_daily_loss_pct.clamp(0.0, 100.0)
            } else {
                0.0
            };
            moved.push("signal_daily_loss_pct");
        }
        moved
    }

    pub fn validate(&self) -> Result<(), String> {
        self.prop_guard.check()?;
        if self.symbols.len() > 100
            || self.symbols.iter().any(|s| {
                s.is_empty()
                    || s.len() > 64
                    || !s
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-+#".contains(&c))
            })
        {
            return Err("symbols must be exact broker names using letters, digits, '.', '_', '-', '+' or '#' (maximum 100)".into());
        }
        if self.watch_symbols.len() > 200
            || self.watch_symbols.iter().any(|s| {
                s.is_empty()
                    || s.len() > 64
                    || !s
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-+#".contains(&c))
            })
        {
            return Err("watch_symbols must be exact broker names using letters, digits, '.', '_', '-', '+' or '#' (maximum 200)".into());
        }
        {
            let mut seen = std::collections::HashSet::new();
            if self.trade_groups.len() > 100
                || self
                    .trade_groups
                    .iter()
                    .any(|g| g.len() < 2 || g.len() > 100)
                || !self
                    .trade_groups
                    .iter()
                    .flatten()
                    .all(|t| *t > 0 && seen.insert(*t))
            {
                return Err(
                    "trade_groups: 2 to 100 tickets in each, and a ticket in one group only".into(),
                );
            }
        }
        if self.symbols.is_empty() {
            return Err("symbols: at least one symbol is required".into());
        }
        self.risk_override.validate()?;
        self.reversal_guard.validate()?;
        self.ai_management.validate()?;
        if !(0.0..=100.0).contains(&self.account_risk_cap_pct) {
            return Err("account_risk_cap_pct must be between 0 and 100".into());
        }
        if !(0.0..=100.0).contains(&self.max_trade_risk_pct) {
            return Err("max_trade_risk_pct must be between 0 and 100".into());
        }
        if !(0.0..=100.0).contains(&self.correlated_exposure_cap_pct) {
            return Err("correlated_exposure_cap_pct must be between 0 and 100".into());
        }
        if !(0.0..=100.0).contains(&self.currency_exposure_cap_pct) {
            return Err("currency_exposure_cap_pct must be between 0 and 100".into());
        }
        if !(0.0..=500.0).contains(&self.account_max_leverage) {
            return Err("account_max_leverage must be between 0 and 500".into());
        }
        if !(0.0..=100.0).contains(&self.signal_daily_loss_pct) {
            return Err("signal_daily_loss_pct must be between 0 and 100".into());
        }
        if !QUOTE_AGE_MS_RANGE.contains(&self.max_quote_age_ms) {
            return Err(
                "max_quote_age_ms must be between 5000 and 300000: the stale-price check stays on"
                    .into(),
            );
        }
        if !STALE_MS_RANGE.contains(&self.max_stale_ms) {
            return Err(
                "max_stale_ms must be between 1000 and 60000: the stale-snapshot check stays on"
                    .into(),
            );
        }
        let dt = &self.daily_target;
        if dt.enabled && !(dt.target_pct > 0.0 && dt.target_pct <= 100.0) {
            return Err("daily_target.target_pct must be between 0 and 100".into());
        }
        if !(0.0..=100.0).contains(&dt.reduced_risk_pct) {
            return Err("daily_target.reduced_risk_pct must be between 0 and 100".into());
        }
        if dt.enabled && !(dt.trail_pct > 0.0 && dt.trail_pct <= 50.0) {
            return Err("daily_target.trail_pct must be between 0 and 50".into());
        }
        if !(0.0..=50.0).contains(&dt.step_pct) {
            return Err("daily_target.step_pct must be between 0 and 50".into());
        }
        let cip = &self.close_in_profit;
        if !(cip.target_cash >= 0.0 && cip.target_cash.is_finite()) {
            return Err("close_in_profit.target_cash must be 0 or more".into());
        }
        if !(0.0..=100.0).contains(&cip.target_pct) {
            return Err("close_in_profit.target_pct must be between 0 and 100".into());
        }
        for (name, r) in std::iter::once(("default", &self.default_rules))
            .chain(self.rules.iter().map(|(k, v)| (k.as_str(), v)))
        {
            validate_rules(name, r)?;
        }
        let mut seen = std::collections::HashSet::new();
        for st in &self.strategies {
            if let crate::rules::strategy::Entry::Research { model } = &st.entry {
                model.validate()?;
            }
            st.validate_plan()?;
            if st.id.trim().is_empty() {
                return Err("strategy: id is required".into());
            }
            // An order-flow check runs only on live exchange order flow,
            // which only Bitcoin has (rules::live_flow).
            if st.enabled {
                if let Some(p) = crate::rules::live_flow::static_problem(st) {
                    return Err(p);
                }
            }
            if !seen.insert(st.id.clone()) {
                return Err(format!("strategy {}: duplicate id", st.id));
            }
            // A session copy and its original never run at once: the
            // original already trades every hour the copy does.
            if st.enabled && !st.split_from.is_empty() {
                if let Some(o) = self
                    .strategies
                    .iter()
                    .find(|o| o.id == st.split_from && o.enabled)
                {
                    return Err(format!(
                        "Turn off {} first: its session copies trade the same hours.",
                        o.name
                    ));
                }
            }
            if !(0.0..=100.0).contains(&st.risk_pct) {
                return Err(format!(
                    "strategy {}: risk_pct must be between 0 and 100",
                    st.id
                ));
            }
            if st.max_positions == 0 {
                return Err(format!(
                    "strategy {}: max_positions must be at least 1",
                    st.id
                ));
            }
            if st.session.start_minute > 1440 || st.session.end_minute > 1440 {
                return Err(format!(
                    "strategy {}: session minutes must be within a day",
                    st.id
                ));
            }
            if let Some(mask) = st.session.uk_hours {
                if mask.iter().all(|d| d & 0b1_1111 == 0) {
                    return Err(format!(
                        "strategy {}: its trading hours have no block switched on",
                        st.id
                    ));
                }
                if mask.iter().any(|d| d & !0b1_1111 != 0) {
                    return Err(format!(
                        "strategy {}: its trading hours name a block that does not exist",
                        st.id
                    ));
                }
            }
            non_negative(&st.id, "tp_r", st.tp_r)?;
            non_negative(&st.id, "daily_loss_stop", st.daily_loss_stop)?;
        }
        for c in &self.signal_channels {
            c.validate_exit_rules()
                .map_err(|e| format!("channel {}: {e}", c.name))?;
            c.copy_stop
                .validate()
                .map_err(|e| format!("channel {}: {e}", c.name))?;
            if let Some(mask) = c.uk_hours {
                if mask.iter().any(|m| m & !0b1_1111 != 0) {
                    return Err(format!(
                        "channel {}: its trading hours name a block that does not exist",
                        c.name
                    ));
                }
                if mask.iter().all(|m| m & 0b1_1111 == 0) {
                    return Err(format!(
                        "channel {}: its trading hours have no block switched on",
                        c.name
                    ));
                }
            }
        }
        Ok(())
    }

    /// True when `symbol` is on the quote/watchlist-only list and not in the
    /// active trading `symbols` list.
    pub fn is_watch_only(&self, symbol: &str) -> bool {
        self.watch_symbols
            .iter()
            .any(|s| s.eq_ignore_ascii_case(symbol))
            && !self.symbols.iter().any(|s| s.eq_ignore_ascii_case(symbol))
    }

    /// Strategies that may act on this symbol right now.
    /// Watch-only symbols (auto-added from MT5 trades or picked on Markets)
    /// are excluded from empty-symbols ("every market") strategies so trading
    /// a new pair by hand never causes a strategy to start trading it.
    pub fn strategies_for<'a>(&'a self, symbol: &str) -> Vec<&'a crate::rules::strategy::Strategy> {
        let watch_only = self.is_watch_only(symbol);
        self.strategies
            .iter()
            .filter(|s| s.enabled && s.trades(symbol) && !(watch_only && s.symbols.is_empty()))
            .collect()
    }
}

fn non_negative(name: &str, field: &str, v: f64) -> Result<(), String> {
    if v.is_nan() || v < 0.0 {
        return Err(format!("{name}.{field} must be >= 0"));
    }
    Ok(())
}

fn validate_rules(name: &str, r: &SymbolRules) -> Result<(), String> {
    non_negative(name, "breakeven.trigger", r.breakeven.trigger.value())?;
    non_negative(name, "breakeven.lock_pips", r.breakeven.lock_pips)?;
    non_negative(
        name,
        "trailing.activate_after",
        r.trailing.activate_after.value(),
    )?;
    non_negative(name, "trailing.distance_pips", r.trailing.distance_pips)?;
    non_negative(name, "trailing.step_pips", r.trailing.step_pips)?;
    if r.trailing.enabled && r.trailing.distance_pips <= 0.0 {
        return Err(format!(
            "{name}.trailing.distance_pips must be > 0 when enabled"
        ));
    }
    if r.layering.enabled && r.layering.count == 0 {
        return Err(format!("{name}.layering.count must be > 0 when enabled"));
    }
    match r.layering.mode {
        LayerMode::Pips { spacing_pips } => {
            if r.layering.enabled && spacing_pips <= 0.0 {
                return Err(format!("{name}.layering.spacing_pips must be > 0"));
            }
        }
        LayerMode::Levels { min_gap_pips } => {
            non_negative(name, "layering.min_gap_pips", min_gap_pips)?
        }
        LayerMode::WithTrade {
            step_r,
            max_adds,
            lock_r,
            ..
        } => {
            if !step_r.is_finite()
                || step_r <= 0.0
                || step_r > 20.0
                || max_adds == 0
                || max_adds > 10
            {
                return Err(format!(
                    "{name}.layering: step_r more than 0 and at most 20, max_adds 1 to 10"
                ));
            }
            if lock_r.is_some_and(|l| !l.is_finite() || !(0.0..=10.0).contains(&l)) {
                return Err(format!("{name}.layering: lock_r 0 to 10"));
            }
        }
    }
    if let LotRule::Scale(f) = r.layering.lot_rule {
        if f <= 0.0 {
            return Err(format!("{name}.layering.lot_rule.factor must be > 0"));
        }
    }
    if let SlMode::PerLayer(p) = r.layering.sl_mode {
        if p <= 0.0 {
            return Err(format!("{name}.layering.sl_mode.pips must be > 0"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {

    #[test]
    fn normalize_fills_a_blank_channel_symbol_with_gold() {
        let mut s = Settings::default();
        let mut c = crate::signals::ChannelConfig::new(-1, "Some Gold Channel");
        c.default_symbol = String::new();
        s.signal_channels.push(c);
        s.normalize();
        assert_eq!(
            s.signal_channels[0].default_symbol, "XAUUSD",
            "a blank symbol must heal to gold"
        );
    }

    #[test]
    fn normalize_leaves_a_named_symbol_alone() {
        let mut s = Settings::default();
        let mut c = crate::signals::ChannelConfig::new(-2, "A BTC Channel");
        c.default_symbol = "BTCUSD".into();
        s.signal_channels.push(c);
        s.normalize();
        assert_eq!(s.signal_channels[0].default_symbol, "BTCUSD");
    }

    use super::*;

    #[test]
    fn defaults_round_trip_json() {
        let s = Settings::default();
        let j = serde_json::to_string_pretty(&s).unwrap();
        let back: Settings = serde_json::from_str(&j).unwrap();
        assert_eq!(back, s);
        assert!(s.validate().is_ok());
    }

    #[test]
    fn partial_json_fills_defaults() {
        let s: Settings = serde_json::from_str(r#"{"symbols":["XAUUSD"]}"#).unwrap();
        assert_eq!(s.symbols, vec!["XAUUSD".to_string()]);
        assert_eq!(s.poll_ms, 200);
        let r: SymbolRules = serde_json::from_str(
            r#"{"breakeven":{"enabled":true,"trigger":{"unit":"cash","value":15}}}"#,
        )
        .unwrap();
        assert!(r.breakeven.enabled);
        assert_eq!(r.breakeven.trigger, Trigger::Cash(15.0));
        assert!(!r.trailing.enabled);
    }

    #[test]
    fn validate_rejects_bad_rules() {
        let mut s = Settings::default();
        s.default_rules.layering.enabled = true;
        s.default_rules.layering.count = 0;
        assert!(s.validate().unwrap_err().contains("layering.count"));
        let mut s = Settings::default();
        s.default_rules.trailing.distance_pips = -1.0;
        assert!(s.validate().is_err());
        let mut s = Settings::default();
        s.rules.insert("BTCUSD".into(), SymbolRules::default());
        s.rules.get_mut("BTCUSD").unwrap().breakeven.lock_pips = -5.0;
        assert!(s.validate().unwrap_err().starts_with("BTCUSD"));
    }

    #[test]
    fn a_channel_from_before_the_trading_rules_reads_as_it_always_traded() {
        let c: crate::signals::ChannelConfig =
            serde_json::from_str(r#"{"id":-1,"name":"old"}"#).unwrap();
        assert!(c.take_profit_plan.is_empty());
        assert_eq!(c.zone_entry, crate::signals::ZoneEntry::Middle);
        assert!(c.accept_relayers);
        assert_eq!(
            c,
            crate::signals::ChannelConfig {
                default_symbol: String::new(),
                ..crate::signals::ChannelConfig::new(-1, "old")
            }
        );
    }

    #[test]
    fn a_take_profit_plan_is_checked_wherever_settings_are_saved() {
        use crate::signals::take_profit::{Step, StopAfter};
        let mut s = Settings::default();
        let mut c = crate::signals::ChannelConfig::new(-1, "Delts");
        c.take_profit_plan = vec![
            Step {
                target: 1,
                close_pct: 50.0,
                stop_after: StopAfter::Breakeven,
            },
            Step {
                target: 2,
                close_pct: 20.0,
                stop_after: StopAfter::Keep,
            },
        ];
        s.signal_channels.push(c);
        assert!(s.validate().is_ok());
        s.signal_channels[0].take_profit_plan[1].close_pct = 60.0;
        let e = s.validate().unwrap_err();
        assert!(
            e.starts_with("channel Delts: take_profit_plan") && e.contains("110%"),
            "{e}"
        );
    }

    #[test]
    fn rules_for_falls_back_to_default() {
        let mut s = Settings::default();
        s.default_rules.breakeven.enabled = true;
        assert!(s.rules_for("XAUUSD").breakeven.enabled);
        s.rules.insert("XAUUSD".into(), SymbolRules::default());
        assert!(!s.rules_for("XAUUSD").breakeven.enabled);
    }

    /// The exact JSON `EngineService` puts on the wire for a phone that holds
    /// an MT5 account. A rename here and the phone silently fails to reach the
    /// broker, on a device with no logs anyone will read.
    #[test]
    fn the_phones_web_terminal_transport_json_parses() {
        let raw = r#"{"kind":"web_term","login":26023760,"password":"secret","server":"VantageMarkets-Demo"}"#;
        let cfg: TransportConfig =
            serde_json::from_str(raw).expect("phone transport JSON must parse");
        match cfg {
            TransportConfig::WebTerm {
                login,
                password,
                server,
            } => {
                assert_eq!(login, 26023760);
                assert_eq!(password, "secret");
                assert_eq!(server, "VantageMarkets-Demo");
            }
            other => panic!("expected WebTerm, got {other:?}"),
        }
    }

    /// New settings, and settings saved without a transport, connect by
    /// native MT5: the connection that places trades.
    #[test]
    fn settings_without_a_transport_connect_by_native_mt5() {
        assert!(matches!(
            TransportConfig::default(),
            TransportConfig::Mt5Native {
                client_build: 6182,
                ..
            }
        ));
        assert!(matches!(
            Settings::default().transport,
            TransportConfig::Mt5Native { .. }
        ));
    }

    /// Retain legacy saved configurations for diagnosis; the host refuses them.
    #[test]
    fn legacy_bridge_transport_json_still_parses_for_diagnosis() {
        let raw = r#"{"kind":"bridge","url":"http://10.0.0.2:8702","token":"t"}"#;
        let cfg: TransportConfig = serde_json::from_str(raw).expect("bridge JSON must parse");
        assert!(matches!(cfg, TransportConfig::Bridge { .. }));
    }

    #[test]
    fn empty_symbols_strategy_does_not_trade_watch_only_symbol() {
        let mut s = Settings::default();
        s.symbols = vec!["XAUUSD".into()];
        s.watch_symbols = vec!["EURUSD".into()];
        let mut st = crate::rules::strategy::Strategy::default();
        st.id = "every_market".into();
        st.enabled = true;
        st.symbols = Vec::new();
        s.strategies.push(st);

        assert!(s.is_watch_only("EURUSD"));
        assert!(!s.is_watch_only("XAUUSD"));
        assert_eq!(s.strategies_for("XAUUSD").len(), 1);
        assert!(s.strategies_for("EURUSD").is_empty());
    }

    #[test]
    fn channel_hours_grid_saves_checks_and_validates() {
        let mut c = crate::signals::ChannelConfig::new(-1, "Desk");
        assert!(c.hours_allow(0), "no grid is every hour");
        let json = serde_json::to_string(&c).unwrap();
        assert!(
            !json.contains("uk_hours"),
            "an unpainted channel saves as before"
        );
        // Weekdays 07-17 UK only.
        c.uk_hours = Some([0b110, 0b110, 0b110, 0b110, 0b110, 0, 0]);
        let back: crate::signals::ChannelConfig =
            serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.uk_hours, c.uk_hours);
        // Mon 6 Jan 2025 (winter, UK = UTC).
        let mon = 1_736_121_600;
        assert!(!c.hours_allow(mon + 6 * 3600), "06:00 UK is off");
        assert!(c.hours_allow(mon + 9 * 3600), "09:00 UK is on");
        assert!(!c.hours_allow(mon + 18 * 3600), "18:00 UK is off");
        assert!(
            !c.hours_allow(mon + 5 * 86_400 + 10 * 3600),
            "Saturday is off"
        );
        // Mon 7 Jul 2025 (summer): 06:30 UTC is 07:30 BST, so on.
        let jul = 1_751_846_400;
        assert!(c.hours_allow(jul + 6 * 3600 + 1800));
        let mut s = Settings::default();
        s.signal_channels.push(c.clone());
        assert!(s.validate().is_ok());
        s.signal_channels[0].uk_hours = Some([0; 7]);
        assert!(s.validate().unwrap_err().contains("no block"));
        s.signal_channels[0].uk_hours = Some([0b10_0000, 0, 0, 0, 0, 0, 0]);
        assert!(s.validate().unwrap_err().contains("does not exist"));
    }
}
