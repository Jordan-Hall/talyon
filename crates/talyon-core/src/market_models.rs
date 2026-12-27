//! Per-market 7-timeframe pure-price & tick decision engine, discovered strategy rules,
//! discipline gate, and plain-English Ask-AI engine.
//!
//! Designed around empirical multi-year (2019–2026) out-of-sample findings:
//! - Dedicated low-capacity linear models per market (`data/models/markets/<SYMBOL>.json`)
//!   outperform over-parameterized MLPs on unseen months, weeks, and days.
//! - Strictly causal 7-timeframe raw features (`ticks + 1m + 5m + 15m + 1h + 4h + 1d`),
//!   zero lagging textbook indicators and zero calendar/month shortcuts.
//! - Discipline sits at the core of every decision: mandatory SL/TP, spread guard,
//!   daily-loss limit, consecutive-loss circuit breaker, and minimum R:R verification.

#[cfg(not(target_arch = "wasm32"))]
use crate::file_cache::FileCache;
use crate::model::Bar;
#[cfg(not(target_arch = "wasm32"))]
use crate::trade_model::TradeModel;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, LazyLock};

pub const MTF_FEATURES: usize = 38;
pub const MTF_V6_FEATURES: usize = 50;

pub const MTF_V6_CROSS_NAMES: [&str; 12] = [
    "fracdiff_d40",
    "peer1_ret1",
    "peer1_ret4",
    "peer2_ret4",
    "rel_spread_p1",
    "rel_spread_p2",
    "levy_dir_p1",
    "levy_dir_p2",
    "levy_vol_price",
    "peer1_vol_ratio",
    "vix_z_lag1",
    "tnx_ret5_lag1",
];

/// Canonical free-broker peer pair for each Nexus v6 cross-asset model.
pub fn v6_peers_for_symbol(raw: &str) -> (&'static str, &'static str) {
    match normalize_symbol(raw).as_str() {
        "EURJPY" => ("USDJPY", "EURUSD"),
        "GBPJPY" => ("USDJPY", "GBPUSD"),
        "AUDUSD" => ("SPX500", "EURUSD"),
        "USDJPY" => ("EURUSD", "SPX500"),
        "EURUSD" => ("GBPUSD", "USDJPY"),
        "GBPUSD" => ("EURUSD", "USDJPY"),
        "USDCAD" => ("EURUSD", "SPX500"),
        "NAS100" => ("SPX500", "GER40"),
        "SPX500" => ("NAS100", "GER40"),
        "GER40" => ("SPX500", "EURUSD"),
        "BTCUSD" => ("ETHUSD", "NAS100"),
        "ETHUSD" => ("BTCUSD", "NAS100"),
        "XAUUSD" => ("XAGUSD", "USDJPY"),
        "XAGUSD" => ("XAUUSD", "USDJPY"),
        _ => ("EURUSD", "SPX500"),
    }
}

/// Optional synchronous cross-asset peer bars & daily macro regime for 50-feature Nexus v6 models.
#[derive(Debug, Clone, Copy, Default)]
pub struct CrossAssetContext<'a> {
    pub peer1_bars: Option<&'a [Bar]>,
    pub peer2_bars: Option<&'a [Bar]>,
    pub vix_z_lag1: f64,
    pub tnx_ret5_lag1: f64,
}

pub const MTF_FEATURE_NAMES: [&str; MTF_FEATURES] = [
    "tick_rate_z",
    "tick_imb_1m",
    "tick_imb_5m",
    "tick_eff_5m",
    "spread_z",
    "m1_ret1",
    "m1_ret5",
    "m1_close_pos",
    "m1_range_ratio",
    "m1_wick_bal",
    "m5_ret1",
    "m5_ret3",
    "m5_body",
    "m5_close_pos",
    "m5_range_ratio",
    "m5_pos20",
    "m15_ret1",
    "m15_ret4",
    "m15_close_pos",
    "m15_range_ratio",
    "m15_pos20",
    "h1_ret1",
    "h1_ret4",
    "h1_close_pos",
    "h1_range_ratio",
    "h1_pos20",
    "h4_ret1",
    "h4_ret4",
    "h4_close_pos",
    "h4_range_ratio",
    "h4_pos20",
    "d1_ret1",
    "d1_ret5",
    "d1_close_pos",
    "d1_range_ratio",
    "d1_pos20",
    "mtf_align",
    "mtf_vol_ratio",
];

/// Optional live microstructure snapshot when tick-level data is available alongside bars.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct TickSnapshot {
    pub bid: f64,
    pub ask: f64,
    #[serde(default)]
    pub median_spread: f64,
    #[serde(default)]
    pub tick_rate_z: Option<f64>,
    #[serde(default)]
    pub tick_imb_1m: Option<f64>,
    #[serde(default)]
    pub tick_imb_5m: Option<f64>,
    #[serde(default)]
    pub tick_eff_5m: Option<f64>,
}

/// Per-market 7-timeframe low-capacity model JSON (`data/models/markets/<SYMBOL>.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerMarketModel {
    pub symbol: String,
    #[serde(default)]
    pub schema: String,
    #[serde(default)]
    pub horizon_tag: String,
    #[serde(default = "default_tf_min")]
    pub decision_tf_min: u32,
    #[serde(default = "default_horizon")]
    pub horizon_bars: usize,
    #[serde(default = "default_sl_mult")]
    pub sl_mult: f64,
    #[serde(default = "default_tp_mult")]
    pub tp_mult: f64,
    #[serde(default = "default_gate_prob")]
    pub gate_prob: f64,
    #[serde(default = "default_gate_gap")]
    pub gate_gap: f64,
    #[serde(default)]
    pub model_name: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub active_features: usize,
    #[serde(default)]
    pub params: usize,
    pub mean: Vec<f64>,
    pub std: Vec<f64>,
    #[serde(default)]
    pub weights: Vec<f64>,
    #[serde(default)]
    pub bias: Vec<f64>,
    #[serde(default)]
    pub samples_train: usize,
    #[serde(default)]
    pub samples_val: usize,
    #[serde(default)]
    pub samples_unseen: usize,
    #[serde(default)]
    pub unseen_logloss: f64,
    #[serde(default)]
    pub baseline_logloss: f64,
    #[serde(default)]
    pub unseen_calls: usize,
    #[serde(default)]
    pub unseen_win_rate: f64,
    #[serde(default)]
    pub unseen_net_r: f64,
    #[serde(default)]
    pub unseen_pf: f64,
    #[serde(default)]
    pub unseen_max_dd: f64,
    #[serde(default)]
    pub unseen_months_pos: Vec<usize>,
    #[serde(default)]
    pub unseen_weeks_pos: Vec<usize>,
    #[serde(default)]
    pub unseen_days_pos: Vec<usize>,
    /// Rolling yearly walk-forward results, when the trainer wrote them.
    #[serde(default)]
    pub walk_forward: Option<WalkForward>,
    /// Optional Nexus v4/v5 (`Dory 2.0 + DeepSeek Engram + TokenSpeed`) kernel.
    /// When present and valid, `predict_features` runs the elastic Dory-Engram
    /// kernel instead of the legacy linear head (100% backward-compatible).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nexus: Option<crate::nexus_kernel::NexusKernel>,
    /// Optional AI Dynamic Exit & Trade-Management Policy (regime-flip cut,
    /// Bellman continuation-value exit, breakeven shield, and AI runner extension).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_policy: Option<crate::nexus_exit::NexusExitPolicy>,
}

/// One walk-forward test period: trained on everything before it, thresholds
/// picked on the year before it, then traded once on it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WalkForwardFold {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub calls: usize,
    #[serde(default)]
    pub net_r: f64,
    #[serde(default)]
    pub pf: f64,
    #[serde(default)]
    pub gross_win: f64,
    #[serde(default)]
    pub gross_loss: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WalkForward {
    #[serde(default)]
    pub folds: Vec<WalkForwardFold>,
}

/// Fewest unseen trades before a profit factor means anything.
pub const GATE_MIN_CALLS: usize = 50;
/// Unseen profit factor a model or rule needs to be allowed to call trades.
pub const GATE_MIN_PF: f64 = 1.10;

/// Whether a model or rule has earned the right to call trades.
#[derive(Debug, Clone, PartialEq)]
pub struct EvidenceGate {
    pub pass: bool,
    /// "verified" (passes), "watch" (roughly break-even) or "research" (loses or too few trades).
    pub status: &'static str,
    /// Plain-English reason, for the explanation shown to the trader.
    pub reason: String,
}

/// The one test every model and rule must pass before it may call a trade:
/// at least [`GATE_MIN_CALLS`] trades on data it never saw, profit factor of
/// at least [`GATE_MIN_PF`], net profit, and profit in most periods (walk-forward
/// folds when the trainer wrote them, otherwise unseen months).
pub fn evidence_gate(
    calls: usize,
    pf: f64,
    net_r: f64,
    months_pos: &[usize],
    walk_forward: Option<&WalkForward>,
) -> EvidenceGate {
    let folds = walk_forward
        .map(|w| w.folds.as_slice())
        .filter(|f| !f.is_empty());
    let (calls, pf, net_r, breadth) = match folds {
        Some(folds) => {
            let calls: usize = folds.iter().map(|f| f.calls).sum();
            let gw: f64 = folds.iter().map(|f| f.gross_win).sum();
            let gl: f64 = folds.iter().map(|f| f.gross_loss).sum();
            let net: f64 = folds.iter().map(|f| f.net_r).sum();
            let pf = if gl > 1e-9 {
                gw / gl
            } else if gw > 0.0 {
                9.99
            } else {
                0.0
            };
            let up = folds.iter().filter(|f| f.net_r > 0.0).count();
            // Two thirds of the walk-forward years must make money.
            (
                calls,
                pf,
                net,
                Some((up, folds.len(), 3 * up >= 2 * folds.len())),
            )
        }
        None => {
            let breadth = match months_pos {
                [up, total, ..] if *total > 0 => Some((*up, *total, 2 * up >= *total)),
                _ => None,
            };
            (calls, pf, net_r, breadth)
        }
    };
    let periods = if folds.is_some() { "years" } else { "months" };
    let fail = if calls < GATE_MIN_CALLS {
        Some(format!(
            "made only {calls} trades on unseen data (needs {GATE_MIN_CALLS})"
        ))
    } else if net_r <= 0.0 || pf < 1.0 {
        Some(format!(
            "lost money on unseen data ({net_r:+.1}R, profit factor {pf:.2})"
        ))
    } else if pf < GATE_MIN_PF {
        Some(format!(
            "showed too thin an edge on unseen data (profit factor {pf:.2}, needs {GATE_MIN_PF:.2})"
        ))
    } else if let Some((up, total, false)) = breadth {
        Some(format!(
            "was profitable in only {up} of {total} unseen {periods}"
        ))
    } else {
        None
    };
    match fail {
        None => EvidenceGate {
            pass: true,
            status: "verified",
            reason: format!(
                "passed the unseen-data test: {calls} trades, {net_r:+.1}R, profit factor {pf:.2}"
            ),
        },
        Some(reason) => EvidenceGate {
            pass: false,
            status: if calls >= GATE_MIN_CALLS && pf >= 1.0 && net_r > 0.0 {
                "watch"
            } else {
                "research"
            },
            reason,
        },
    }
}

impl PerMarketModel {
    /// Whether these are the candles it was trained and tested on. It says nothing about others.
    pub fn fits(&self, bars: &[Bar]) -> bool {
        crate::nexus_v9_use::candle_secs(bars) == Some(i64::from(self.decision_tf_min) * 60)
    }

    pub fn gate(&self) -> EvidenceGate {
        evidence_gate(
            self.unseen_calls,
            self.unseen_pf,
            self.unseen_net_r,
            &self.unseen_months_pos,
            self.walk_forward.as_ref(),
        )
    }
}

fn default_tf_min() -> u32 {
    15
}
fn default_horizon() -> usize {
    16
}
fn default_sl_mult() -> f64 {
    1.5
}
fn default_tp_mult() -> f64 {
    2.25
}
fn default_gate_prob() -> f64 {
    0.42
}
fn default_gate_gap() -> f64 {
    0.06
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleCondition {
    pub feature_idx: usize,
    pub feature: String,
    pub op: String, // "<=" or ">"
    pub threshold: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredRule {
    pub symbol: String,
    #[serde(default)]
    pub horizon_tag: String,
    #[serde(default = "default_tf_min")]
    pub decision_tf_min: u32,
    #[serde(default = "default_horizon")]
    pub horizon_bars: usize,
    #[serde(default = "default_sl_mult")]
    pub sl_mult: f64,
    #[serde(default = "default_tp_mult")]
    pub tp_mult: f64,
    pub side: String, // "LONG" or "SHORT"
    #[serde(default)]
    pub depth: usize,
    pub rule_text: String,
    pub conditions: Vec<RuleCondition>,
    #[serde(default)]
    pub val_calls: usize,
    #[serde(default)]
    pub val_wr: f64,
    #[serde(default)]
    pub val_net_r: f64,
    #[serde(default)]
    pub val_pf: f64,
    #[serde(default)]
    pub unseen_calls: usize,
    #[serde(default)]
    pub unseen_wr: f64,
    #[serde(default)]
    pub unseen_net_r: f64,
    #[serde(default)]
    pub unseen_pf: f64,
    #[serde(default)]
    pub unseen_max_dd: f64,
    #[serde(default)]
    pub unseen_months_pos: Vec<usize>,
    #[serde(default)]
    pub unseen_weeks_pos: Vec<usize>,
    #[serde(default)]
    pub walk_forward: Option<WalkForward>,
}

impl DiscoveredRule {
    pub fn gate(&self) -> EvidenceGate {
        evidence_gate(
            self.unseen_calls,
            self.unseen_pf,
            self.unseen_net_r,
            &self.unseen_months_pos,
            self.walk_forward.as_ref(),
        )
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiscoveredRulesFile {
    #[serde(default)]
    pub schema: String,
    #[serde(default)]
    pub verified_rules: Vec<DiscoveredRule>,
}

/// Core discipline guardrails enforced on every AI trade or scalp proposal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisciplineConfig {
    #[serde(default = "default_max_daily_loss_pct")]
    pub max_daily_loss_pct: f64,
    #[serde(default = "default_max_consec_losses")]
    pub max_consecutive_losses: u32,
    #[serde(default = "default_max_spread_r")]
    pub max_spread_r: f64,
    #[serde(default = "default_min_rr")]
    pub min_rr: f64,
    #[serde(default = "default_risk_pct")]
    pub risk_per_trade_pct: f64,
    #[serde(default)]
    pub current_daily_loss_pct: f64,
    #[serde(default)]
    pub current_consecutive_losses: u32,
}

fn default_max_daily_loss_pct() -> f64 {
    2.0
}
fn default_max_consec_losses() -> u32 {
    3
}
fn default_max_spread_r() -> f64 {
    0.25
}
fn default_min_rr() -> f64 {
    1.25
}
fn default_risk_pct() -> f64 {
    0.5
}

impl Default for DisciplineConfig {
    fn default() -> Self {
        Self {
            max_daily_loss_pct: default_max_daily_loss_pct(),
            max_consecutive_losses: default_max_consec_losses(),
            max_spread_r: default_max_spread_r(),
            min_rr: default_min_rr(),
            risk_per_trade_pct: default_risk_pct(),
            current_daily_loss_pct: 0.0,
            current_consecutive_losses: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisciplineAudit {
    pub allow_execution: bool,
    pub score: u8,
    pub daily_loss_ok: bool,
    pub consecutive_loss_ok: bool,
    pub spread_ok: bool,
    pub rr_ok: bool,
    pub sl_tp_ok: bool,
    pub blocks: Vec<String>,
    pub checklist: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeatureDriver {
    pub feature: String,
    pub value: f64,
    pub contribution: f64,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StructureExitPlan {
    pub sl: f64,
    pub sl_reason: String,
    pub tp1: f64,
    pub tp1_rr: f64,
    pub tp1_reason: String,
    pub tp2: f64,
    pub tp2_rr: f64,
    pub tp2_reason: String,
    pub breakeven_trigger: String,
    pub trailing_rule: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeterministicStrategyCode {
    pub symbol: String,
    pub side: String,
    pub horizon: String,
    pub unseen_pf: f64,
    pub unseen_net_r: f64,
    pub plain_english: String,
    pub pine_script: String,
    pub rust_code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiTradeDecision {
    pub symbol: String,
    pub mode: String,       // "scalp" | "swing" | "auto"
    pub action: String,     // "BUY" | "SELL" | "WAIT"
    pub raw_signal: String, // signal before discipline blocks
    pub confidence: f64,
    pub p_buy: f64,
    pub p_sell: f64,
    pub p_flat: f64,
    pub model_used: String,
    pub model_params: usize,
    pub model_unseen_pf: f64,
    pub model_unseen_net_r: f64,
    pub matched_rule: Option<String>,
    pub entry: f64,
    pub stop_loss: f64,
    pub take_profit: f64,
    pub risk_distance: f64,
    pub rr: f64,
    pub spread_r: f64,
    pub recommended_risk_pct: f64,
    pub exit_plan: Option<StructureExitPlan>,
    pub timeframe_summary: HashMap<String, f64>,
    pub top_drivers: Vec<FeatureDriver>,
    pub discipline: DisciplineAudit,
    pub explanation: String,
    /// How long the model or rule behind this was trained to hold a trade.
    #[serde(default)]
    pub hold_minutes: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelCatalogueEntry {
    pub id: String,
    pub symbol: String,
    pub kind: String,
    pub horizon: String,
    pub params: usize,
    pub active_features: usize,
    pub unseen_calls: usize,
    pub unseen_win_rate: f64,
    pub unseen_net_r: f64,
    pub unseen_pf: f64,
    pub unseen_max_dd: f64,
    pub unseen_months_pos: Vec<usize>,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiAnswer {
    pub question: String,
    pub intent: String,
    pub symbol: Option<String>,
    pub answer: String,
    pub bullets: Vec<String>,
    pub decision: Option<AiTradeDecision>,
    pub discipline_tip: String,
}

pub fn normalize_symbol(raw: &str) -> String {
    let s = raw.trim().to_ascii_uppercase();
    match s.as_str() {
        "GOLD" | "XAU" | "XAU/USD" => "XAUUSD".into(),
        "SILVER" | "XAG" | "XAG/USD" => "XAGUSD".into(),
        "NASDAQ" | "NDX" | "US100" | "USTEC" => "NAS100".into(),
        "SP500" | "S&P" | "S&P500" | "US500" => "SPX500".into(),
        "DAX" | "DAX40" | "DE40" | "GER30" | "GER50" => "GER40".into(),
        "FTSE" | "FTSE100" | "UKX" => "UK100".into(),
        "DOW" | "US30" | "DJ30" => "US30".into(),
        "BTC" | "BITCOIN" | "BTC/USD" => "BTCUSD".into(),
        "ETH" | "ETHEREUM" | "ETH/USD" => "ETHUSD".into(),
        "EUR/USD" | "EURO" => "EURUSD".into(),
        "GBP/USD" | "CABLE" => "GBPUSD".into(),
        "USD/JPY" | "YEN" => "USDJPY".into(),
        "USD/CAD" | "LOONIE" => "USDCAD".into(),
        "AUD/USD" | "AUSSIE" => "AUDUSD".into(),
        "EUR/JPY" => "EURJPY".into(),
        "GBP/JPY" => "GBPJPY".into(),
        other => other.replace('/', ""),
    }
}

fn softmax3(z: [f64; 3]) -> [f64; 3] {
    let m = z[0].max(z[1]).max(z[2]);
    let e0 = (z[0] - m).exp();
    let e1 = (z[1] - m).exp();
    let e2 = (z[2] - m).exp();
    let sum = e0 + e1 + e2;
    if sum <= 0.0 || !sum.is_finite() {
        [1.0 / 3.0; 3]
    } else {
        [e0 / sum, e1 / sum, e2 / sum]
    }
}

fn rolling_mean(vals: &[f64], win: usize) -> f64 {
    if vals.is_empty() {
        return 1e-6;
    }
    let start = vals.len().saturating_sub(win);
    let slice = &vals[start..];
    let s: f64 = slice.iter().copied().sum();
    (s / slice.len() as f64).max(1e-9)
}

/// Strictly causal HTF snapshot (ret1, ret_k, close_pos, range_ratio, pos20, run_rng, scale)
/// computed from base bars using ONLY bars up to the end of `bars`.
fn causal_htf_last(bars: &[Bar], tf_sec: i64, ret_k: usize) -> (f64, f64, f64, f64, f64, f64, f64) {
    if bars.is_empty() {
        return (0.0, 0.0, 0.0, 0.0, 0.0, 1e-6, 1e-6);
    }
    // Aggregate bars into causal time buckets
    struct B {
        id: i64,
        h: f64,
        l: f64,
        c: f64,
    }
    let mut buckets: Vec<B> = Vec::new();
    for bar in bars {
        let bid = bar.time.div_euclid(tf_sec);
        if let Some(last) = buckets.last_mut() {
            if last.id == bid {
                if bar.high > last.h {
                    last.h = bar.high;
                }
                if bar.low < last.l {
                    last.l = bar.low;
                }
                last.c = bar.close;
                continue;
            }
        }
        buckets.push(B {
            id: bid,
            h: bar.high,
            l: bar.low,
            c: bar.close,
        });
    }
    let nb = buckets.len();
    let cur = &buckets[nb - 1];
    let run_rng = (cur.h - cur.l).max(1e-9);
    let prior_end = nb.saturating_sub(1);
    let prior_ranges: Vec<f64> = if prior_end > 0 {
        let st = prior_end.saturating_sub(20);
        buckets[st..prior_end]
            .iter()
            .map(|b| (b.h - b.l).max(1e-9))
            .collect()
    } else {
        vec![run_rng]
    };
    let sc = rolling_mean(&prior_ranges, 20);
    let c_prev1 = buckets[nb.saturating_sub(2)].c;
    let c_prevk = buckets[nb.saturating_sub(1 + ret_k)].c;
    let ret1 = ((cur.c - c_prev1) / sc).clamp(-8.0, 8.0);
    let retk = ((cur.c - c_prevk) / sc).clamp(-8.0, 8.0);
    let close_pos = ((cur.c - cur.l) / run_rng - 0.5).clamp(-0.5, 0.5);
    let rng_ratio = (1.0 + run_rng / sc).ln().clamp(0.0, 4.0);

    let st20 = nb.saturating_sub(20);
    let mut hh20 = f64::NEG_INFINITY;
    let mut ll20 = f64::INFINITY;
    for b in &buckets[st20..] {
        if b.h > hh20 {
            hh20 = b.h;
        }
        if b.l < ll20 {
            ll20 = b.l;
        }
    }
    let pos20 = ((cur.c - ll20) / (hh20 - ll20).max(sc) - 0.5).clamp(-0.5, 0.5);
    (ret1, retk, close_pos, rng_ratio, pos20, run_rng, sc)
}

/// Extract the exact 38 strictly-causal 7-timeframe raw spot + tick features from a bar stream
/// (any base resolution: M1, M5, M15, or H1) plus optional live tick snapshot.
pub fn extract_mtf_features(
    bars: &[Bar],
    tick: Option<TickSnapshot>,
) -> Option<([f64; MTF_FEATURES], f64)> {
    if bars.len() < 25 {
        return None;
    }
    let n = bars.len();
    let last = &bars[n - 1];
    let rngs: Vec<f64> = bars.iter().map(|b| (b.high - b.low).max(1e-9)).collect();
    let vols: Vec<f64> = bars.iter().map(|b| b.volume.max(1.0)).collect();
    let scale_base = rolling_mean(&rngs, 20);
    let med_vol = rolling_mean(&vols, 48);

    // 1) Ticks microstructure (live tick snapshot when present, else causal bar-volume proxy)
    let tick_rate_z = tick
        .and_then(|t| t.tick_rate_z)
        .unwrap_or_else(|| (1.0 + last.volume.max(1.0) / med_vol).ln().clamp(0.0, 4.0));
    let last_rng = rngs[n - 1];
    let body_last = ((last.close - last.open) / last_rng).clamp(-1.0, 1.0);
    let tick_imb_1m = tick.and_then(|t| t.tick_imb_1m).unwrap_or(body_last);
    let mut imb5 = 0.0;
    let st5 = n.saturating_sub(5);
    for i in st5..n {
        imb5 += (bars[i].close - bars[i].open) / rngs[i];
    }
    imb5 /= (n - st5) as f64;
    let tick_imb_5m = tick.and_then(|t| t.tick_imb_5m).unwrap_or(imb5);
    let mut sum_abs = 0.0;
    for i in (st5 + 1)..n {
        sum_abs += (bars[i].close - bars[i - 1].close).abs();
    }
    let eff_fallback =
        ((last.close - bars[st5].open).abs() / sum_abs.max(last_rng)).clamp(0.0, 1.0);
    let tick_eff_5m = tick.and_then(|t| t.tick_eff_5m).unwrap_or(eff_fallback);

    let spread_z = if let Some(t) = tick {
        let sp = (t.ask - t.bid).max(0.0);
        let med_sp = if t.median_spread > 0.0 {
            t.median_spread
        } else {
            (scale_base * 0.08).max(1e-9)
        };
        (1.0 + sp / med_sp).ln().clamp(0.0, 4.0)
    } else {
        0.693 // ln(2) = normal 1.0x median spread
    };

    // 2) 1m / base-bar raw price
    let m1_ret1 = ((last.close - bars[n - 2].close) / scale_base).clamp(-8.0, 8.0);
    let m1_ret5 = ((last.close - bars[n.saturating_sub(6)].close) / scale_base).clamp(-8.0, 8.0);
    let m1_cpos = ((last.close - last.low) / last_rng - 0.5).clamp(-0.5, 0.5);
    let m1_rrat = (1.0 + last_rng / scale_base).ln().clamp(0.0, 4.0);
    let uw = last.high - last.open.max(last.close);
    let lw = last.open.min(last.close) - last.low;
    let m1_wbal = ((lw - uw) / last_rng).clamp(-1.0, 1.0);

    // 3..7) Strictly causal 5m, 15m, 1h, 4h, 1d buckets
    let (m5_r1, m5_r3, m5_cpos, m5_rrat, m5_p20, _, _) = causal_htf_last(bars, 300, 3);
    let (m15_r1, m15_r4, m15_cpos, m15_rrat, m15_p20, m15_rng, _) = causal_htf_last(bars, 900, 4);
    let (h1_r1, h1_r4, h1_cpos, h1_rrat, h1_p20, _, _) = causal_htf_last(bars, 3600, 4);
    let (h4_r1, h4_r4, h4_cpos, h4_rrat, h4_p20, _, _) = causal_htf_last(bars, 14400, 4);
    let (d1_r1, d1_r5, d1_cpos, d1_rrat, d1_p20, _, d1_sc) = causal_htf_last(bars, 86400, 5);

    let sign = |v: f64| {
        if v > 0.0 {
            1.0
        } else if v < 0.0 {
            -1.0
        } else {
            0.0
        }
    };
    let mtf_align = (sign(m5_r1) + sign(m15_r1) + sign(h1_r1) + sign(h4_r1) + sign(d1_r1)) / 5.0;
    let mtf_vol_ratio = (m15_rng.max(1e-9) / (d1_sc / 48.0).max(1e-9))
        .ln()
        .clamp(-4.0, 4.0);

    let feats = [
        tick_rate_z,
        tick_imb_1m,
        tick_imb_5m,
        tick_eff_5m,
        spread_z,
        m1_ret1,
        m1_ret5,
        m1_cpos,
        m1_rrat,
        m1_wbal,
        m5_r1,
        m5_r3,
        body_last,
        m5_cpos,
        m5_rrat,
        m5_p20,
        m15_r1,
        m15_r4,
        m15_cpos,
        m15_rrat,
        m15_p20,
        h1_r1,
        h1_r4,
        h1_cpos,
        h1_rrat,
        h1_p20,
        h4_r1,
        h4_r4,
        h4_cpos,
        h4_rrat,
        h4_p20,
        d1_r1,
        d1_r5,
        d1_cpos,
        d1_rrat,
        d1_p20,
        mtf_align,
        mtf_vol_ratio,
    ];
    Some((feats, scale_base))
}

/// Extract the 50-feature Nexus v6 vector (38 base MTF + 12 causal Cross-Asset / Lévy Area /
/// FracDiff / Macro features) bit-exact with `tools/train_nexus_v6.py`.
/// When peer bars are absent, peer channels degrade cleanly to neutral `0.0` while `fracdiff_d40`
/// and `levy_vol_price` still compute directly from the target symbol's bars.
pub fn extract_mtf_v6_features(
    bars: &[Bar],
    tick: Option<TickSnapshot>,
    decision_tf_min: u32,
    cross: Option<&CrossAssetContext<'_>>,
) -> Option<([f64; MTF_V6_FEATURES], f64)> {
    let (base38, scale_base) = extract_mtf_features(bars, tick)?;
    let seq24 = crate::nexus_kernel::extract_bar_sequence(bars, decision_tf_min, 24);
    let sn = seq24.len();

    // 1) Exact sign-equivariant FracDiff (d=0.40, window=20) on cumulative normalized returns
    let mut cum_r = Vec::with_capacity(sn);
    let mut acc = 0.0;
    for b in &seq24 {
        acc += b[0];
        cum_r.push(acc);
    }
    let fd40 = (crate::nexus_kernel::fractional_diff_last(&cum_r, 0.40, 20) / 3.0).clamp(-6.0, 6.0);

    // 2) Rough-Path Depth-2 Lévy Area: Volume -> Price (last 8 bars)
    let w = sn.min(8);
    let mut sym_r = [0.0; 8];
    let mut d_lvol = [0.0; 8];
    let mut sym_r4 = 0.0;
    if w >= 2 {
        let off = sn - w;
        for t in 0..w {
            sym_r[t] = seq24[off + t][0];
            let prev_lv = if off + t > 0 { seq24[off + t - 1][5] } else { seq24[off + t][5] };
            d_lvol[t] = seq24[off + t][5] - prev_lv;
        }
        let s4 = w.saturating_sub(4);
        sym_r4 = (sym_r[s4..w].iter().sum::<f64>() * 0.5).clamp(-6.0, 6.0);
    }
    let levy_vp = crate::nexus_kernel::levy_area_lead_lag(&d_lvol[..w], &sym_r[..w]);

    // 3) Peer 1 & Peer 2 synchronous returns, relative spread & directional Lévy lead-lag
    let extract_peer = |pbars: Option<&[Bar]>| -> ([f64; 8], usize, f64, f64, f64) {
        let Some(pb) = pbars.filter(|b| b.len() >= 10) else {
            return ([0.0; 8], 0, 0.0, 0.0, 0.0);
        };
        let pseq = crate::nexus_kernel::extract_bar_sequence(pb, decision_tf_min, 24);
        let pn = pseq.len();
        let pw = pn.min(8);
        if pw < 2 {
            return ([0.0; 8], 0, 0.0, 0.0, 0.0);
        }
        let mut pr = [0.0; 8];
        let off = pn - pw;
        for t in 0..pw {
            pr[t] = pseq[off + t][0];
        }
        let r1 = pr[pw - 1];
        let s4 = pw.saturating_sub(4);
        let r4 = (pr[s4..pw].iter().sum::<f64>() * 0.5).clamp(-6.0, 6.0);
        // Volatility ratio proxy from recent bar log_range average
        let vr = (pseq[pn - pw..pn].iter().map(|b| b[4]).sum::<f64>() / pw as f64).clamp(-2.0, 3.0);
        (pr, pw, r1, r4, vr)
    };

    let (p1_r, p1_w, p1_r1, p1_r4, p1_vr) = extract_peer(cross.and_then(|c| c.peer1_bars));
    let (p2_r, p2_w, _p2_r1, p2_r4, _) = extract_peer(cross.and_then(|c| c.peer2_bars));

    let rel_p1 = (sym_r4 - p1_r4).clamp(-6.0, 6.0);
    let rel_p2 = (sym_r4 - p2_r4).clamp(-6.0, 6.0);

    let m1 = w.min(p1_w);
    let levy_p1 = if m1 >= 2 {
        (crate::nexus_kernel::levy_area_lead_lag(&p1_r[p1_w - m1..p1_w], &sym_r[w - m1..w])
            * p1_r4.tanh())
        .clamp(-4.0, 4.0)
    } else {
        0.0
    };
    let m2 = w.min(p2_w);
    let levy_p2 = if m2 >= 2 {
        (crate::nexus_kernel::levy_area_lead_lag(&p2_r[p2_w - m2..p2_w], &sym_r[w - m2..w])
            * p2_r4.tanh())
        .clamp(-4.0, 4.0)
    } else {
        0.0
    };

    let vix_z = cross.map_or(0.0, |c| if c.vix_z_lag1.is_finite() { c.vix_z_lag1.clamp(-4.0, 5.0) } else { 0.0 });
    let tnx_r5 = cross.map_or(0.0, |c| if c.tnx_ret5_lag1.is_finite() { c.tnx_ret5_lag1.clamp(-4.0, 4.0) } else { 0.0 });

    let mut out = [0.0; MTF_V6_FEATURES];
    out[..MTF_FEATURES].copy_from_slice(&base38);
    out[38] = fd40;
    out[39] = p1_r1;
    out[40] = p1_r4;
    out[41] = p2_r4;
    out[42] = rel_p1;
    out[43] = rel_p2;
    out[44] = levy_p1;
    out[45] = levy_p2;
    out[46] = levy_vp;
    out[47] = p1_vr;
    out[48] = vix_z;
    out[49] = tnx_r5;
    Some((out, scale_base))
}

impl PerMarketModel {
    /// Predict probabilities & top drivers from raw bars + optional cross-asset context.
    /// Automatically handles BOTH 38-feature (Nexus v4/v5) and 50-feature (Nexus v6) models,
    /// using the zero-alloc `f32` SIMD `CompiledNexusKernel` hot path when valid!
    pub fn predict_bars_with_cross_context(
        &self,
        bars: &[Bar],
        tick: Option<TickSnapshot>,
        cross: Option<&CrossAssetContext<'_>>,
    ) -> Option<([f64; 3], Vec<FeatureDriver>, crate::nexus_kernel::NexusOutput)> {
        let fdim = self.mean.len();
        if fdim == MTF_V6_FEATURES {
            let (raw50, scale_base) =
                extract_mtf_v6_features(bars, tick, self.decision_tf_min, cross)?;
            let spread_in_scale = tick
                .filter(|t| t.ask > t.bid && scale_base > 0.0)
                .map(|t| (t.ask - t.bid) / scale_base);
            let seq = crate::nexus_kernel::extract_bar_sequence(bars, self.decision_tf_min, 8);
            let (probs, drivers, out) =
                self.predict_slice_with_seq_and_spread(&raw50, Some(&seq), spread_in_scale);
            Some((probs, drivers, out))
        } else {
            // A daily stock or futures model reads its own 28 features, which are not built
            // here. The first 28 of these 38 are different measurements.
            if fdim != MTF_FEATURES {
                return None;
            }
            let (raw38, scale_base) = extract_mtf_features(bars, tick)?;
            let spread_in_scale = tick
                .filter(|t| t.ask > t.bid && scale_base > 0.0)
                .map(|t| (t.ask - t.bid) / scale_base);
            let seq = crate::nexus_kernel::extract_bar_sequence(bars, self.decision_tf_min, 8);
            let (probs, drivers, out) =
                self.predict_slice_with_seq_and_spread(&raw38, Some(&seq), spread_in_scale);
            Some((probs, drivers, out))
        }
    }

    /// General slice predictor supporting both 38-feature (v5) and 50-feature (v6) models via `CompiledNexusKernel`.
    pub fn predict_slice_with_seq_and_spread(
        &self,
        raw_feats: &[f64],
        seq: Option<&[[f64; crate::nexus_kernel::SEQ_BAR_FEATURES]]>,
        spread_in_scale: Option<f64>,
    ) -> ([f64; 3], Vec<FeatureDriver>, crate::nexus_kernel::NexusOutput) {
        let f = self.mean.len();
        let neutral = crate::nexus_kernel::NexusOutput {
            probs: [1.0 / 3.0; 3],
            pred_vol: 0.0,
            loops_used: 0,
            engram_gate_mean: 0.0,
            state: crate::nexus_kernel::ControlState::FastExitK1,
        };
        if f == 0 || self.std.len() != f || raw_feats.len() < f {
            return ([1.0 / 3.0; 3], Vec::new(), neutral);
        }
        let mut x = vec![0.0; f];
        for j in 0..f {
            x[j] = ((raw_feats[j] - self.mean[j]) / self.std[j].max(1e-3)).clamp(-8.0, 8.0);
        }
        let feat_name = |j: usize| -> &'static str {
            if j < MTF_FEATURES {
                MTF_FEATURE_NAMES[j]
            } else if j - MTF_FEATURES < MTF_V6_CROSS_NAMES.len() {
                MTF_V6_CROSS_NAMES[j - MTF_FEATURES]
            } else {
                "cross_feat"
            }
        };

        if let Some(nexus) = self.nexus.as_ref().filter(|n| n.is_valid() && n.feat_dim == f) {
            let out = if let Some(ck) = crate::nexus_fast::CompiledNexusKernel::compile(nexus) {
                let mut sc = ck.new_scratch();
                ck.predict_fast(&x, seq, spread_in_scale, &mut sc)
            } else {
                nexus.predict_elastic_with_seq(&x, seq, spread_in_scale)
            };
            let skip_w = if nexus.w_skip.len() == 3 * f {
                &nexus.w_skip
            } else if self.weights.len() == 3 * f {
                &self.weights
            } else {
                &[][..]
            };
            let mut drivers: Vec<FeatureDriver> = if !skip_w.is_empty() {
                (0..f)
                    .map(|j| {
                        let contrib = (skip_w[j] - skip_w[f + j]) * x[j];
                        let nm = feat_name(j);
                        FeatureDriver {
                            feature: nm.to_string(),
                            value: (raw_feats[j] * 1000.0).round() / 1000.0,
                            contribution: (contrib * 10000.0).round() / 10000.0,
                            note: describe_feature(nm, raw_feats[j]),
                        }
                    })
                    .filter(|d| d.contribution.abs() > 0.002)
                    .collect()
            } else {
                Vec::new()
            };
            drivers.sort_by(|a, b| {
                b.contribution
                    .abs()
                    .partial_cmp(&a.contribution.abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            drivers.truncate(5);
            return (out.probs, drivers, out);
        }

        if f == MTF_FEATURES {
            let mut arr = [0.0; MTF_FEATURES];
            arr.copy_from_slice(&raw_feats[..MTF_FEATURES]);
            let (p, dr) = self.predict_features_with_seq_and_spread(&arr, seq, spread_in_scale);
            let mut out = neutral;
            out.probs = p;
            return (p, dr, out);
        }
        ([1.0 / 3.0; 3], Vec::new(), neutral)
    }

    pub fn predict_features(&self, feats: &[f64; MTF_FEATURES]) -> ([f64; 3], Vec<FeatureDriver>) {
        self.predict_features_with_seq_and_spread(feats, None, None)
    }

    pub fn predict_features_with_spread(
        &self,
        feats: &[f64; MTF_FEATURES],
        spread_in_scale: Option<f64>,
    ) -> ([f64; 3], Vec<FeatureDriver>) {
        self.predict_features_with_seq_and_spread(feats, None, spread_in_scale)
    }

    pub fn predict_bars_and_features(
        &self,
        bars: &[Bar],
        feats: &[f64; MTF_FEATURES],
        spread_in_scale: Option<f64>,
    ) -> ([f64; 3], Vec<FeatureDriver>) {
        // Automatically support 50-feature Nexus v6 models even via legacy 38-feature call sites!
        if self.mean.len() == MTF_V6_FEATURES {
            if let Some((probs, drivers, _)) =
                self.predict_bars_with_cross_context(bars, None, None)
            {
                return (probs, drivers);
            }
        }
        let needs_seq = self.nexus.as_ref().map_or(false, |n| {
            n.temporal_gdp.is_some()
                || n.temporal_engram.is_some()
                || n.extra_members
                    .iter()
                    .any(|m| m.temporal_gdp.is_some() || m.temporal_engram.is_some())
        });
        let seq = if needs_seq {
            Some(crate::nexus_kernel::extract_bar_sequence(
                bars,
                self.decision_tf_min,
                8,
            ))
        } else {
            None
        };
        self.predict_features_with_seq_and_spread(feats, seq.as_deref(), spread_in_scale)
    }

    pub fn predict_features_with_seq_and_spread(
        &self,
        feats: &[f64; MTF_FEATURES],
        seq: Option<&[[f64; crate::nexus_kernel::SEQ_BAR_FEATURES]]>,
        spread_in_scale: Option<f64>,
    ) -> ([f64; 3], Vec<FeatureDriver>) {
        if self.mean.len() != MTF_FEATURES || self.std.len() != MTF_FEATURES {
            return ([1.0 / 3.0; 3], Vec::new());
        }
        let mut x = [0.0; MTF_FEATURES];
        for j in 0..MTF_FEATURES {
            x[j] = ((feats[j] - self.mean[j]) / self.std[j].max(1e-3)).clamp(-8.0, 8.0);
        }

        // Nexus v4/v5 (Dory 2.0 Temporal GDP + ELR + DeepSeek Engram + TokenSpeed FSM) path
        if let Some(nexus) = self.nexus.as_ref().filter(|n| n.is_valid()) {
            let out = nexus.predict_elastic_with_seq(&x, seq, spread_in_scale);
            let skip_w = if nexus.w_skip.len() == 3 * MTF_FEATURES {
                &nexus.w_skip
            } else if self.weights.len() == 3 * MTF_FEATURES {
                &self.weights
            } else {
                &[][..]
            };
            let mut drivers: Vec<FeatureDriver> = if !skip_w.is_empty() {
                (0..MTF_FEATURES)
                    .map(|j| {
                        let contrib = (skip_w[j] - skip_w[MTF_FEATURES + j]) * x[j];
                        FeatureDriver {
                            feature: MTF_FEATURE_NAMES[j].to_string(),
                            value: (feats[j] * 1000.0).round() / 1000.0,
                            contribution: (contrib * 10000.0).round() / 10000.0,
                            note: describe_feature(MTF_FEATURE_NAMES[j], feats[j]),
                        }
                    })
                    .filter(|d| d.contribution.abs() > 0.002)
                    .collect()
            } else {
                Vec::new()
            };
            drivers.sort_by(|a, b| {
                b.contribution
                    .abs()
                    .partial_cmp(&a.contribution.abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            drivers.truncate(5);
            return (out.probs, drivers);
        }

        if self.weights.len() != 3 * MTF_FEATURES || self.bias.len() != 3 {
            return ([1.0 / 3.0; 3], Vec::new());
        }
        let mut z = [0.0; 3];
        for c in 0..3 {
            let mut s = self.bias[c];
            for j in 0..MTF_FEATURES {
                s += self.weights[c * MTF_FEATURES + j] * x[j];
            }
            z[c] = s;
        }
        let probs = softmax3(z);
        // Rank top directional (Buy - Sell) contributors for plain-English explainability
        let mut drivers: Vec<FeatureDriver> = (0..MTF_FEATURES)
            .map(|j| {
                let contrib = (self.weights[j] - self.weights[MTF_FEATURES + j]) * x[j];
                FeatureDriver {
                    feature: MTF_FEATURE_NAMES[j].to_string(),
                    value: (feats[j] * 1000.0).round() / 1000.0,
                    contribution: (contrib * 10000.0).round() / 10000.0,
                    note: describe_feature(MTF_FEATURE_NAMES[j], feats[j]),
                }
            })
            .filter(|d| d.contribution.abs() > 0.002)
            .collect();
        drivers.sort_by(|a, b| {
            b.contribution
                .abs()
                .partial_cmp(&a.contribution.abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        drivers.truncate(5);
        (probs, drivers)
    }

    /// Re-evaluate an open trade on newly closed bars using this model's live Nexus v5/v6
    /// probabilities + its configured (or default) [`crate::nexus_exit::NexusExitPolicy`].
    pub fn evaluate_open_trade(
        &self,
        bars: &[Bar],
        tick: Option<TickSnapshot>,
        pos: &crate::nexus_exit::OpenPositionState,
    ) -> Option<crate::nexus_exit::ExitDecision> {
        let (_, _, ai_out) = self.predict_bars_with_cross_context(bars, tick, None)?;
        let policy = self.exit_policy.clone().unwrap_or_default();
        Some(policy.evaluate(pos, &ai_out))
    }
}

impl DiscoveredRule {
    pub fn matches(&self, feats: &[f64; MTF_FEATURES]) -> bool {
        if self.conditions.is_empty() {
            return false;
        }
        self.conditions.iter().all(|c| {
            if c.feature_idx >= MTF_FEATURES {
                return false;
            }
            let v = feats[c.feature_idx];
            match c.op.as_str() {
                "<=" => v <= c.threshold,
                "<" => v < c.threshold,
                ">" => v > c.threshold,
                ">=" => v >= c.threshold,
                _ => false,
            }
        })
    }
}

fn describe_feature(name: &str, v: f64) -> String {
    match name {
        "tick_rate_z" => {
            if v < 0.5 {
                "Quiet live tick participation".into()
            } else if v > 1.0 {
                "Elevated live tick flow".into()
            } else {
                "Normal live tick activity".into()
            }
        }
        "spread_z" => {
            if v <= 0.75 {
                "Tight live spread".into()
            } else {
                "Widened live spread".into()
            }
        }
        "d1_pos20" => {
            if v > 0.2 {
                "Daily price near upper 20-day range".into()
            } else if v < -0.2 {
                "Daily price near lower 20-day range".into()
            } else {
                "Daily price mid-range".into()
            }
        }
        "d1_range_ratio" => {
            if v > 0.6 {
                "Active/expanding daily range".into()
            } else {
                "Calm/compressed daily range".into()
            }
        }
        "h4_pos20" => {
            if v <= -0.3 {
                "4H stretched into lower range flush".into()
            } else if v >= 0.3 {
                "4H stretched into upper range".into()
            } else {
                "4H balanced mid-range".into()
            }
        }
        "h4_ret4" => {
            if v > 0.5 {
                "Strong 4H upward momentum".into()
            } else if v < -0.5 {
                "Sharp 4H downward flush".into()
            } else {
                "Flat 4H momentum".into()
            }
        }
        "h1_pos20" => {
            if v > 0.25 {
                "1H rallied into upper 20H range".into()
            } else if v < -0.25 {
                "1H pulled into lower 20H range".into()
            } else {
                "1H mid-range".into()
            }
        }
        "mtf_align" => {
            if v >= 0.6 {
                "Multi-timeframe bullish alignment".into()
            } else if v <= -0.6 {
                "Multi-timeframe bearish alignment".into()
            } else {
                "Mixed timeframes".into()
            }
        }
        _ => format!("{name} = {v:+.2}"),
    }
}

/// Built-in cross-year verified (unseen 2025 + unseen 2026) fallback rules discovered from 2.46B real ticks.
pub fn builtin_verified_rules() -> Vec<DiscoveredRule> {
    vec![
        DiscoveredRule {
            symbol: "GER40".into(),
            horizon_tag: "intraday_15m_1.5R".into(),
            decision_tf_min: 15,
            horizon_bars: 16,
            sl_mult: 1.5,
            tp_mult: 2.25,
            side: "LONG".into(),
            depth: 3,
            rule_text: "d1_range_ratio > +0.201 AND h4_pos20 <= -0.329 AND h4_range_ratio > +0.810"
                .into(),
            conditions: vec![
                RuleCondition {
                    feature_idx: 34,
                    feature: "d1_range_ratio".into(),
                    op: ">".into(),
                    threshold: 0.201,
                },
                RuleCondition {
                    feature_idx: 30,
                    feature: "h4_pos20".into(),
                    op: "<=".into(),
                    threshold: -0.329,
                },
                RuleCondition {
                    feature_idx: 29,
                    feature: "h4_range_ratio".into(),
                    op: ">".into(),
                    threshold: 0.810,
                },
            ],
            val_calls: 135,
            val_wr: 0.489,
            val_net_r: 14.9,
            val_pf: 1.23,
            unseen_calls: 123,
            unseen_wr: 0.496,
            unseen_net_r: 18.6,
            unseen_pf: 1.31,
            unseen_max_dd: 8.5,
            unseen_months_pos: vec![8, 11],
            unseen_weeks_pos: vec![19, 30],
            walk_forward: None,
        },
        DiscoveredRule {
            symbol: "USDJPY".into(),
            horizon_tag: "intraday_15m_1.5R".into(),
            decision_tf_min: 15,
            horizon_bars: 16,
            sl_mult: 1.5,
            tp_mult: 2.25,
            side: "SHORT".into(),
            depth: 3,
            rule_text: "d1_pos20 <= -0.008 AND tick_rate_z <= +0.429 AND h1_pos20 > +0.274".into(),
            conditions: vec![
                RuleCondition {
                    feature_idx: 35,
                    feature: "d1_pos20".into(),
                    op: "<=".into(),
                    threshold: -0.008,
                },
                RuleCondition {
                    feature_idx: 0,
                    feature: "tick_rate_z".into(),
                    op: "<=".into(),
                    threshold: 0.429,
                },
                RuleCondition {
                    feature_idx: 25,
                    feature: "h1_pos20".into(),
                    op: ">".into(),
                    threshold: 0.274,
                },
            ],
            val_calls: 119,
            val_wr: 0.529,
            val_net_r: 18.3,
            val_pf: 1.37,
            unseen_calls: 97,
            unseen_wr: 0.557,
            unseen_net_r: 15.5,
            unseen_pf: 1.41,
            unseen_max_dd: 8.0,
            unseen_months_pos: vec![5, 6],
            unseen_weeks_pos: vec![11, 14],
            walk_forward: None,
        },
        DiscoveredRule {
            symbol: "EURJPY".into(),
            horizon_tag: "intraday_15m_1.5R".into(),
            decision_tf_min: 15,
            horizon_bars: 16,
            sl_mult: 1.5,
            tp_mult: 2.25,
            side: "LONG".into(),
            depth: 3,
            rule_text: "d1_range_ratio <= +0.428 AND d1_pos20 > -0.394 AND h4_ret4 <= -1.545"
                .into(),
            conditions: vec![
                RuleCondition {
                    feature_idx: 34,
                    feature: "d1_range_ratio".into(),
                    op: "<=".into(),
                    threshold: 0.428,
                },
                RuleCondition {
                    feature_idx: 35,
                    feature: "d1_pos20".into(),
                    op: ">".into(),
                    threshold: -0.394,
                },
                RuleCondition {
                    feature_idx: 27,
                    feature: "h4_ret4".into(),
                    op: "<=".into(),
                    threshold: -1.545,
                },
            ],
            val_calls: 42,
            val_wr: 0.524,
            val_net_r: 6.4,
            val_pf: 1.28,
            unseen_calls: 49,
            unseen_wr: 0.551,
            unseen_net_r: 8.7,
            unseen_pf: 1.37,
            unseen_max_dd: 7.3,
            unseen_months_pos: vec![6, 10],
            unseen_weeks_pos: vec![15, 24],
            walk_forward: None,
        },
        DiscoveredRule {
            symbol: "NAS100".into(),
            horizon_tag: "intraday_15m_1.5R".into(),
            decision_tf_min: 15,
            horizon_bars: 16,
            sl_mult: 1.5,
            tp_mult: 2.25,
            side: "LONG".into(),
            depth: 2,
            rule_text: "spread_z <= +0.735 AND h4_ret4 > +0.653".into(),
            conditions: vec![
                RuleCondition {
                    feature_idx: 4,
                    feature: "spread_z".into(),
                    op: "<=".into(),
                    threshold: 0.735,
                },
                RuleCondition {
                    feature_idx: 27,
                    feature: "h4_ret4".into(),
                    op: ">".into(),
                    threshold: 0.653,
                },
            ],
            val_calls: 610,
            val_wr: 0.508,
            val_net_r: 56.6,
            val_pf: 1.20,
            unseen_calls: 600,
            unseen_wr: 0.445,
            unseen_net_r: 18.4,
            unseen_pf: 1.06,
            unseen_max_dd: 31.5,
            unseen_months_pos: vec![3, 10],
            unseen_weeks_pos: vec![19, 42],
            walk_forward: None,
        },
        DiscoveredRule {
            symbol: "EURJPY".into(),
            horizon_tag: "swing_60m_2.0R".into(),
            decision_tf_min: 60,
            horizon_bars: 16,
            sl_mult: 1.5,
            tp_mult: 3.0,
            side: "LONG".into(),
            depth: 3,
            rule_text: "h1_pos20 > -0.328 AND d1_ret5 > -2.496 AND d1_pos20 <= -0.322".into(),
            conditions: vec![
                RuleCondition {
                    feature_idx: 25,
                    feature: "h1_pos20".into(),
                    op: ">".into(),
                    threshold: -0.328,
                },
                RuleCondition {
                    feature_idx: 32,
                    feature: "d1_ret5".into(),
                    op: ">".into(),
                    threshold: -2.496,
                },
                RuleCondition {
                    feature_idx: 35,
                    feature: "d1_pos20".into(),
                    op: "<=".into(),
                    threshold: -0.322,
                },
            ],
            val_calls: 43,
            val_wr: 0.512,
            val_net_r: 10.7,
            val_pf: 1.53,
            unseen_calls: 67,
            unseen_wr: 0.478,
            unseen_net_r: 18.4,
            unseen_pf: 1.62,
            unseen_max_dd: 5.6,
            unseen_months_pos: vec![4, 5],
            unseen_weeks_pos: vec![8, 11],
            walk_forward: None,
        },
        DiscoveredRule {
            symbol: "GBPJPY".into(),
            horizon_tag: "swing_60m_2.0R".into(),
            decision_tf_min: 60,
            horizon_bars: 16,
            sl_mult: 1.5,
            tp_mult: 3.0,
            side: "LONG".into(),
            depth: 3,
            rule_text: "d1_range_ratio > +0.505 AND m15_pos20 <= -0.383 AND d1_ret5 <= -1.737"
                .into(),
            conditions: vec![
                RuleCondition {
                    feature_idx: 34,
                    feature: "d1_range_ratio".into(),
                    op: ">".into(),
                    threshold: 0.505,
                },
                RuleCondition {
                    feature_idx: 20,
                    feature: "m15_pos20".into(),
                    op: "<=".into(),
                    threshold: -0.383,
                },
                RuleCondition {
                    feature_idx: 32,
                    feature: "d1_ret5".into(),
                    op: "<=".into(),
                    threshold: -1.737,
                },
            ],
            val_calls: 17,
            val_wr: 0.529,
            val_net_r: 7.9,
            val_pf: 2.36,
            unseen_calls: 18,
            unseen_wr: 0.444,
            unseen_net_r: 1.9,
            unseen_pf: 1.18,
            unseen_max_dd: 4.3,
            unseen_months_pos: vec![2, 6],
            unseen_weeks_pos: vec![2, 8],
            walk_forward: None,
        },
        DiscoveredRule {
            symbol: "XAUUSD".into(),
            horizon_tag: "swing_60m_2.0R".into(),
            decision_tf_min: 60,
            horizon_bars: 16,
            sl_mult: 1.5,
            tp_mult: 3.0,
            side: "LONG".into(),
            depth: 3,
            rule_text: "d1_range_ratio <= +0.520 AND d1_ret5 > +2.198 AND h4_pos20 > +0.399".into(),
            conditions: vec![
                RuleCondition {
                    feature_idx: 34,
                    feature: "d1_range_ratio".into(),
                    op: "<=".into(),
                    threshold: 0.520,
                },
                RuleCondition {
                    feature_idx: 32,
                    feature: "d1_ret5".into(),
                    op: ">".into(),
                    threshold: 2.198,
                },
                RuleCondition {
                    feature_idx: 30,
                    feature: "h4_pos20".into(),
                    op: ">".into(),
                    threshold: 0.399,
                },
            ],
            val_calls: 33,
            val_wr: 0.576,
            val_net_r: 18.2,
            val_pf: 2.24,
            unseen_calls: 15,
            unseen_wr: 0.400,
            unseen_net_r: 0.6,
            unseen_pf: 1.07,
            unseen_max_dd: 3.7,
            unseen_months_pos: vec![2, 4],
            unseen_weeks_pos: vec![2, 7],
            walk_forward: None,
        },
    ]
}

/// Ordered candidate directories containing Talyon's verified AI model assets
/// (`manifest.json`, `nexus_router.json`, `trade_lm.json`, `markets/*.json`, `futures/*.json`).
///
/// Priority:
/// 1. Explicit `TALYON_MODELS_DIR` or `GD_MODELS_DIR` environment variable
/// 2. `data/models` (working directory)
/// 3. `web/public/models` (bundled verified models in the repository/workspace)
/// 4. Workspace-relative `../../data/models` and `../../web/public/models` (for tests/binaries run from crate subdirs)
#[cfg(not(target_arch = "wasm32"))]
pub fn candidate_models_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::with_capacity(6);
    if let Ok(dir) = std::env::var("TALYON_MODELS_DIR").or_else(|_| std::env::var("GD_MODELS_DIR")) {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            dirs.push(std::path::PathBuf::from(trimmed));
        }
    }
    for rel in ["data/models", "web/public/models"] {
        let p = std::path::PathBuf::from(rel);
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    let manifest_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for rel in ["data/models", "web/public/models"] {
        let p = manifest_root.join(rel);
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    dirs
}

/// Resolve the active models directory: honors explicit `TALYON_MODELS_DIR`/`GD_MODELS_DIR`
/// first, then falls back cleanly to whichever of `data/models` or bundled `web/public/models`
/// exists on disk.
#[cfg(not(target_arch = "wasm32"))]
pub fn resolve_models_dir() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("TALYON_MODELS_DIR").or_else(|_| std::env::var("GD_MODELS_DIR")) {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            return std::path::PathBuf::from(trimmed);
        }
    }
    let candidates = candidate_models_dirs();
    // Prefer a verified runtime bundle directory containing `manifest.json` over a partial
    // training checkpoint folder (e.g. `data/models` holding only raw `.safetensors`).
    for dir in &candidates {
        if dir.join("manifest.json").is_file() {
            return dir.clone();
        }
    }
    for dir in &candidates {
        if dir.is_dir() {
            return dir.clone();
        }
    }
    std::path::PathBuf::from("web/public/models")
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_per_market_model(models_dir: &Path, symbol: &str) -> Option<Arc<PerMarketModel>> {
    let sym = normalize_symbol(symbol);
    let primary = models_dir.join("markets").join(format!("{sym}.json"));
    if let Some(m) = MARKET_MODELS.get(&primary) {
        return Some(m);
    }
    // If the caller passed a default/non-existent dir, fall back cleanly to bundled candidates
    // only when no explicit env override was provided.
    if std::env::var("TALYON_MODELS_DIR").is_err() && std::env::var("GD_MODELS_DIR").is_err() {
        for dir in candidate_models_dirs() {
            if dir == models_dir {
                continue;
            }
            if let Some(m) = MARKET_MODELS.get(&dir.join("markets").join(format!("{sym}.json"))) {
                return Some(m);
            }
        }
    }
    None
}

#[cfg(not(target_arch = "wasm32"))]
static MARKET_MODELS: FileCache<PerMarketModel> = FileCache::new();
#[cfg(not(target_arch = "wasm32"))]
static RULES: FileCache<DiscoveredRulesFile> = FileCache::new();
#[cfg(not(target_arch = "wasm32"))]
static GLOBAL_MODELS: FileCache<TradeModel> = FileCache::new();

/// The rules that apply now: the installed file's, or the built-in ones.
#[cfg(not(target_arch = "wasm32"))]
pub struct VerifiedRules(Option<Arc<DiscoveredRulesFile>>);

#[cfg(not(target_arch = "wasm32"))]
impl std::ops::Deref for VerifiedRules {
    type Target = [DiscoveredRule];
    fn deref(&self) -> &[DiscoveredRule] {
        static BUILTIN: LazyLock<Vec<DiscoveredRule>> = LazyLock::new(builtin_verified_rules);
        self.0.as_ref().map_or(&BUILTIN, |f| &f.verified_rules)
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_verified_rules(models_dir: &Path) -> VerifiedRules {
    let path = models_dir.join("markets").join("discovered_rules.json");
    VerifiedRules(RULES.get(&path).filter(|f| !f.verified_rules.is_empty()))
}

/// The evidence gate for a global swing/scalp model file: its holdout trades,
/// and its holdout log-loss must beat always guessing the base rates.
pub fn global_gate(v: &serde_json::Value) -> EvidenceGate {
    let f = |k: &str| v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0);
    trade_model_gate(
        v.get("holdout_calls").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
        f("holdout_pf"),
        f("holdout_net_r"),
        f("holdout_logloss"),
        f("baseline_logloss"),
        v.get("walk_forward")
            .and_then(|w| serde_json::from_value::<WalkForward>(w.clone()).ok())
            .as_ref(),
    )
}

fn trade_model_gate(
    calls: usize,
    pf: f64,
    net_r: f64,
    logloss: f64,
    baseline: f64,
    walk_forward: Option<&WalkForward>,
) -> EvidenceGate {
    let gate = evidence_gate(calls, pf, net_r, &[], walk_forward);
    if gate.pass && !(logloss > 0.0 && logloss < baseline) {
        return EvidenceGate {
            pass: false,
            status: "research",
            reason: "predicts no better than base rates on unseen data".into(),
        };
    }
    gate
}

#[cfg(not(target_arch = "wasm32"))]
pub fn list_model_catalogue(models_dir: &Path) -> Vec<ModelCatalogueEntry> {
    let mut out = Vec::new();
    for global in ["swing", "scalp"] {
        let p = models_dir.join(format!("{global}.json"));
        if let Ok(raw) = std::fs::read_to_string(&p) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                let pf = v.get("holdout_pf").and_then(|x| x.as_f64()).unwrap_or(0.0);
                out.push(ModelCatalogueEntry {
                    id: global.to_string(),
                    symbol: "MULTI".to_string(),
                    kind: v
                        .get("device")
                        .and_then(|x| x.as_str())
                        .unwrap_or("global")
                        .to_string(),
                    horizon: if global == "scalp" {
                        "5m Scalp".into()
                    } else {
                        "H1/D1 Swing".into()
                    },
                    params: v.get("params").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
                    active_features: 24,
                    unseen_calls: v.get("holdout_calls").and_then(|x| x.as_u64()).unwrap_or(0)
                        as usize,
                    unseen_win_rate: v
                        .get("holdout_win_rate")
                        .and_then(|x| x.as_f64())
                        .unwrap_or(0.0),
                    unseen_net_r: v
                        .get("holdout_net_r")
                        .and_then(|x| x.as_f64())
                        .unwrap_or(0.0),
                    unseen_pf: pf,
                    unseen_max_dd: 0.0,
                    unseen_months_pos: Vec::new(),
                    status: global_gate(&v).status.into(),
                });
            }
        }
    }
    let markets_dir = models_dir.join("markets");
    if let Ok(entries) = std::fs::read_dir(&markets_dir) {
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().and_then(|s| s.to_str()) == Some("json")
                    && p.file_name().and_then(|s| s.to_str()) != Some("discovered_rules.json")
            })
            .collect();
        files.sort();
        for p in files {
            if let Some(m) = MARKET_MODELS.get(&p) {
                let status = m.gate().status.to_string();
                out.push(ModelCatalogueEntry {
                    id: format!("market:{}", m.symbol),
                    symbol: m.symbol.clone(),
                    kind: m.model_name.clone(),
                    horizon: if m.horizon_tag.is_empty() {
                        format!("{}m", m.decision_tf_min)
                    } else {
                        m.horizon_tag.clone()
                    },
                    params: m.params,
                    active_features: m.active_features,
                    unseen_calls: m.unseen_calls,
                    unseen_win_rate: m.unseen_win_rate,
                    unseen_net_r: m.unseen_net_r,
                    unseen_pf: m.unseen_pf,
                    unseen_max_dd: m.unseen_max_dd,
                    unseen_months_pos: m.unseen_months_pos.clone(),
                    status,
                });
            }
        }
    }
    out
}

pub fn evaluate_discipline(
    cfg: &DisciplineConfig,
    raw_signal: &str,
    spread_r: f64,
    rr: f64,
    sl_valid: bool,
) -> DisciplineAudit {
    let daily_loss_ok = cfg.current_daily_loss_pct < cfg.max_daily_loss_pct;
    let consecutive_loss_ok = cfg.current_consecutive_losses < cfg.max_consecutive_losses;
    let spread_ok = spread_r <= cfg.max_spread_r;
    let rr_ok = rr >= cfg.min_rr;
    let sl_tp_ok = sl_valid;

    let mut blocks = Vec::new();
    let mut checklist = Vec::new();

    if daily_loss_ok {
        checklist.push(format!(
            "Daily loss {:.2}% < {:.2}% cap",
            cfg.current_daily_loss_pct, cfg.max_daily_loss_pct
        ));
    } else {
        blocks.push(format!(
            "Daily loss limit reached ({:.2}% >= {:.2}%) — step away until tomorrow.",
            cfg.current_daily_loss_pct, cfg.max_daily_loss_pct
        ));
    }
    if consecutive_loss_ok {
        checklist.push(format!(
            "Loss streak {}/{} (no tilt lock)",
            cfg.current_consecutive_losses, cfg.max_consecutive_losses
        ));
    } else {
        blocks.push(format!(
            "Revenge-trade lock: {} consecutive losses — cool down before next entry.",
            cfg.current_consecutive_losses
        ));
    }
    if spread_ok {
        checklist.push(format!(
            "Spread cost {:.2}R <= {:.2}R limit",
            spread_r, cfg.max_spread_r
        ));
    } else {
        blocks.push(format!(
            "Spread too wide ({:.2}R > {:.2}R) — skip illiquid spike.",
            spread_r, cfg.max_spread_r
        ));
    }
    if rr_ok {
        checklist.push(format!(
            "Reward-to-risk {:.2}R >= {:.2}R minimum",
            rr, cfg.min_rr
        ));
    } else {
        blocks.push(format!("R:R {:.2} below {:.2} minimum.", rr, cfg.min_rr));
    }
    if sl_tp_ok {
        checklist.push("Mandatory SL and TP attached".into());
    } else {
        blocks.push("Missing valid stop-loss/take-profit distance.".into());
    }

    let checks = [
        daily_loss_ok,
        consecutive_loss_ok,
        spread_ok,
        rr_ok,
        sl_tp_ok,
    ];
    let passed = checks.iter().filter(|&&b| b).count();
    let score = (passed * 20) as u8;
    let allow_execution = raw_signal != "WAIT" && blocks.is_empty();

    DisciplineAudit {
        allow_execution,
        score,
        daily_loss_ok,
        consecutive_loss_ok,
        spread_ok,
        rr_ok,
        sl_tp_ok,
        blocks,
        checklist,
    }
}

/// Compute market-structure-anchored Stop Loss, TP1 (front-running opposing swing/PDH/PDL),
/// TP2 (outer liquidity pool), breakeven rule, and structural swing trailing rule.
pub fn compute_structure_exits(
    bars: &[Bar],
    entry: f64,
    is_long: bool,
    scale_base: f64,
    default_sl_mult: f64,
    default_tp_mult: f64,
) -> StructureExitPlan {
    let atr = scale_base.max(1e-9);
    let n = bars.len();
    let lookback_start = n.saturating_sub(90);

    // 1. Collect confirmed 3-bar swing highs & swing lows (strictly causal: i-1 confirmed by i)
    let mut swing_highs: Vec<f64> = Vec::new();
    let mut swing_lows: Vec<f64> = Vec::new();
    if n >= 5 {
        for i in (lookback_start.max(1))..(n - 1) {
            if bars[i].high >= bars[i - 1].high && bars[i].high > bars[i + 1].high {
                swing_highs.push(bars[i].high);
            }
            if bars[i].low <= bars[i - 1].low && bars[i].low < bars[i + 1].low {
                swing_lows.push(bars[i].low);
            }
        }
    }

    // 2. Prior-day high / low (PDH / PDL) as institutional liquidity magnets
    let last_day = bars.last().map(|b| b.time.div_euclid(86_400)).unwrap_or(0);
    let mut pdh = f64::NEG_INFINITY;
    let mut pdl = f64::INFINITY;
    let mut prev_day_seen = i64::MIN;
    for b in bars.iter().rev() {
        let d = b.time.div_euclid(86_400);
        if d < last_day {
            if prev_day_seen == i64::MIN {
                prev_day_seen = d;
            }
            if d == prev_day_seen {
                pdh = pdh.max(b.high);
                pdl = pdl.min(b.low);
            } else {
                break;
            }
        }
    }
    let has_pd = pdh.is_finite() && pdl.is_finite();

    let min_sl = 0.70 * atr;
    let max_sl = 2.60 * atr;
    let wick_buf = 0.20 * atr;
    let frontrun_buf = 0.10 * atr;

    // 3. Structure-anchored Stop Loss
    let (sl, sl_reason) = if is_long {
        let struct_low = swing_lows
            .iter()
            .copied()
            .filter(|&lv| {
                let d = entry - (lv - wick_buf);
                d >= min_sl && d <= max_sl
            })
            .fold(None::<f64>, |acc, lv| {
                Some(acc.map_or(lv, |best| best.max(lv))) // nearest structural low below entry
            });
        if let Some(lv) = struct_low {
            (
                lv - wick_buf,
                format!("Below recent swing low ({lv:.5}) + 0.20 ATR wick buffer"),
            )
        } else {
            (
                entry - default_sl_mult * atr,
                format!("ATR structural fallback ({default_sl_mult:.2}x range)"),
            )
        }
    } else {
        let struct_high = swing_highs
            .iter()
            .copied()
            .filter(|&lv| {
                let d = (lv + wick_buf) - entry;
                d >= min_sl && d <= max_sl
            })
            .fold(None::<f64>, |acc, lv| {
                Some(acc.map_or(lv, |best| best.min(lv))) // nearest structural high above entry
            });
        if let Some(lv) = struct_high {
            (
                lv + wick_buf,
                format!("Above recent swing high ({lv:.5}) + 0.20 ATR wick buffer"),
            )
        } else {
            (
                entry + default_sl_mult * atr,
                format!("ATR structural fallback ({default_sl_mult:.2}x range)"),
            )
        }
    };

    let risk = (entry - sl).abs().max(1e-9);
    let min_tp1_dist = 1.25 * risk;
    let default_tp1_dist = (default_tp_mult * atr).max(1.5 * risk);
    let min_tp2_dist = 2.10 * risk;

    // 4. Opposing structural liquidity pools for TP1 (front-run) & TP2 (runner)
    let mut targets: Vec<(f64, String)> = Vec::new();
    if is_long {
        for &sh in &swing_highs {
            if sh - frontrun_buf > entry + min_tp1_dist {
                targets.push((sh - frontrun_buf, format!("Front-run swing high ({sh:.5})")));
            }
        }
        if has_pd && pdh - frontrun_buf > entry + min_tp1_dist {
            targets.push((
                pdh - frontrun_buf,
                format!("Front-run Prior Day High ({pdh:.5})"),
            ));
        }
        targets.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    } else {
        for &slv in &swing_lows {
            if slv + frontrun_buf < entry - min_tp1_dist {
                targets.push((
                    slv + frontrun_buf,
                    format!("Front-run swing low ({slv:.5})"),
                ));
            }
        }
        if has_pd && pdl + frontrun_buf < entry - min_tp1_dist {
            targets.push((
                pdl + frontrun_buf,
                format!("Front-run Prior Day Low ({pdl:.5})"),
            ));
        }
        targets.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    }

    let (tp1, tp1_reason) = targets.first().cloned().unwrap_or_else(|| {
        let p = if is_long {
            entry + default_tp1_dist
        } else {
            entry - default_tp1_dist
        };
        (
            p,
            format!(
                "Clean {:.2}R target (no nearer opposing swing)",
                default_tp1_dist / risk
            ),
        )
    });
    let tp1_rr = ((tp1 - entry).abs() / risk * 100.0).round() / 100.0;

    let (tp2, tp2_reason) = targets
        .iter()
        .find(|(lv, _)| (lv - entry).abs() >= min_tp2_dist && (lv - tp1).abs() >= 0.4 * risk)
        .cloned()
        .unwrap_or_else(|| {
            let d = (tp1 - entry).abs().max(default_tp1_dist) * 1.55;
            let p = if is_long { entry + d } else { entry - d };
            (p, format!("Outer structural runner ({:.2}R)", d / risk))
        });
    let tp2_rr = ((tp2 - entry).abs() / risk * 100.0).round() / 100.0;

    StructureExitPlan {
        sl,
        sl_reason,
        tp1,
        tp1_rr,
        tp1_reason,
        tp2,
        tp2_rr,
        tp2_reason,
        breakeven_trigger: format!(
            "Take 50% partial at TP1 ({tp1:.5}, {tp1_rr:.2}R) and move SL to Breakeven (+0.05R)."
        ),
        trailing_rule: if is_long {
            "Trail remaining 50% runner below each newly confirmed 3-bar Higher Low until TP2 or structure break.".into()
        } else {
            "Trail remaining 50% runner above each newly confirmed 3-bar Lower High until TP2 or structure break.".into()
        },
    }
}

/// Compile any AI-discovered multi-timeframe rule into transparent, deterministic Pine Script v5
/// and Rust code (including market-structure stops, TP1 partial + BE, and structural runner trail).
pub fn compile_deterministic_strategy(rule: &DiscoveredRule) -> DeterministicStrategyCode {
    let is_long = rule.side.eq_ignore_ascii_case("LONG");
    let fn_name = format!(
        "signal_{}_{}",
        rule.symbol.to_ascii_lowercase(),
        rule.side.to_ascii_lowercase()
    );
    let rust_conds: Vec<String> = rule
        .conditions
        .iter()
        .map(|c| {
            format!(
                "feats[{}] {} {:.4} /* {} */",
                c.feature_idx, c.op, c.threshold, c.feature
            )
        })
        .collect();
    let rust_expr = if rust_conds.is_empty() {
        "false".to_string()
    } else {
        rust_conds.join(" &&\n        ")
    };
    let rust_code = format!(
        "/// Deterministic rule discovered on 2019-2024, validated 2025 (PF {:.2}), unseen 2026 (PF {:.2}, {:+.1}R)\npub fn {fn_name}(feats: &[f64; 38]) -> bool {{\n    {rust_expr}\n}}",
        rule.val_pf, rule.unseen_pf, rule.unseen_net_r
    );

    let pine_dir = if is_long {
        "strategy.long"
    } else {
        "strategy.short"
    };
    let pine_cond_comments: Vec<String> = rule
        .conditions
        .iter()
        .map(|c| format!("//   {} {} {:+.3}", c.feature, c.op, c.threshold))
        .collect();
    let pine_script = format!(
        "//@version=5\nstrategy(\"Talyon AI Discovered: {} {} ({})\", overlay=true, initial_capital=10000, default_qty_type=strategy.percent_of_equity, default_qty_value=1)\n// Verified out-of-sample — Val 2025 PF: {:.2} | Strictly Unseen 2026 PF: {:.2} ({:+.1}R, {} trades)\n// Discovered 7-TF Pure Spot Conditions (zero lagging indicators, zero calendar bias):\n{}\n\n// Multi-timeframe strictly causal spot measurements\nd1_hi = request.security(syminfo.tickerid, \"D\", high, lookahead=barmerge.lookahead_off)\nd1_lo = request.security(syminfo.tickerid, \"D\", low, lookahead=barmerge.lookahead_off)\nd1_rng = math.max(d1_hi - d1_lo, syminfo.mintick)\nd1_med = ta.sma(d1_rng, 20)\nd1_range_ratio = math.log(1.0 + d1_rng / math.max(d1_med, syminfo.mintick))\nd1_hh20 = request.security(syminfo.tickerid, \"D\", ta.highest(high, 20), lookahead=barmerge.lookahead_off)\nd1_ll20 = request.security(syminfo.tickerid, \"D\", ta.lowest(low, 20), lookahead=barmerge.lookahead_off)\nd1_pos20 = (close - d1_ll20) / math.max(d1_hh20 - d1_ll20, d1_med) - 0.5\n\nh4_hi = request.security(syminfo.tickerid, \"240\", high, lookahead=barmerge.lookahead_off)\nh4_lo = request.security(syminfo.tickerid, \"240\", low, lookahead=barmerge.lookahead_off)\nh4_rng = math.max(h4_hi - h4_lo, syminfo.mintick)\nh4_med = ta.sma(h4_rng, 20)\nh4_range_ratio = math.log(1.0 + h4_rng / math.max(h4_med, syminfo.mintick))\nh4_hh20 = request.security(syminfo.tickerid, \"240\", ta.highest(high, 20), lookahead=barmerge.lookahead_off)\nh4_ll20 = request.security(syminfo.tickerid, \"240\", ta.lowest(low, 20), lookahead=barmerge.lookahead_off)\nh4_pos20 = (close - h4_ll20) / math.max(h4_hh20 - h4_ll20, h4_med) - 0.5\nh4_ret4 = (close - request.security(syminfo.tickerid, \"240\", close[4], lookahead=barmerge.lookahead_off)) / math.max(h4_med, syminfo.mintick)\n\nh1_hh20 = request.security(syminfo.tickerid, \"60\", ta.highest(high, 20), lookahead=barmerge.lookahead_off)\nh1_ll20 = request.security(syminfo.tickerid, \"60\", ta.lowest(low, 20), lookahead=barmerge.lookahead_off)\nh1_pos20 = (close - h1_ll20) / math.max(h1_hh20 - h1_ll20, ta.atr(14)) - 0.5\n\n// Market-Structure Stop Loss (recent swing + 0.2 ATR buffer) & Opposing Swing TP1 / TP2\natr = ta.atr(14)\nswingLow = ta.lowest(low, 12)\nswingHigh = ta.highest(high, 12)\nslPrice = {}\nrisk = math.max(math.abs(close - slPrice), 0.7 * atr)\ntp1Price = {}\ntp2Price = {}\n\n// Deterministic entry predicate\ntrigger = ({})\nif trigger and strategy.position_size == 0\n    strategy.entry(\"AI_Rule\", {pine_dir})\n    strategy.exit(\"TP1_50pct\", \"AI_Rule\", qty_percent=50, stop=slPrice, limit=tp1Price)\n    strategy.exit(\"TP2_Runner\", \"AI_Rule\", stop=slPrice, limit=tp2Price)",
        rule.symbol,
        rule.side,
        rule.horizon_tag,
        rule.val_pf,
        rule.unseen_pf,
        rule.unseen_net_r,
        rule.unseen_calls,
        pine_cond_comments.join("\n"),
        if is_long {
            "swingLow - 0.2 * atr"
        } else {
            "swingHigh + 0.2 * atr"
        },
        if is_long {
            "math.max(close + 1.5 * risk, swingHigh - 0.1 * atr)"
        } else {
            "math.min(close - 1.5 * risk, swingLow + 0.1 * atr)"
        },
        if is_long {
            "close + 2.5 * risk"
        } else {
            "close - 2.5 * risk"
        },
        rule.rule_text
            .replace(" AND ", " and ")
            .replace(
                "tick_rate_z",
                "math.log(1.0 + volume / math.max(ta.sma(volume, 48), 1.0))"
            )
            .replace("spread_z", "0.693"),
    );

    let plain_english = format!(
        "{} {} ({}) — Discovered purely from raw multi-timeframe price & tick structure (zero lagging indicators). Entry: IF {}. Exit using Market Structure: anchor SL beyond the nearest confirmed 3-bar swing + 0.20 ATR wick buffer, take 50% partial + Breakeven front-running the nearest opposing swing/PDH/PDL (TP1), and trail the remaining 50% runner behind confirmed swings toward outer liquidity (TP2). Verified across unseen 2025 (PF {:.2}) and strictly unseen 2026 (PF {:.2}, {:+.1}R).",
        rule.symbol,
        rule.side,
        rule.horizon_tag,
        rule.rule_text,
        rule.val_pf,
        rule.unseen_pf,
        rule.unseen_net_r
    );

    DeterministicStrategyCode {
        symbol: rule.symbol.clone(),
        side: rule.side.clone(),
        horizon: rule.horizon_tag.clone(),
        unseen_pf: rule.unseen_pf,
        unseen_net_r: rule.unseen_net_r,
        plain_english,
        pine_script,
        rust_code,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn hold_minutes(bars: usize, candle_minutes: u32) -> u32 {
    u32::try_from(bars)
        .unwrap_or(u32::MAX)
        .saturating_mul(candle_minutes)
}

#[cfg(not(target_arch = "wasm32"))]
fn no_model_gate() -> EvidenceGate {
    EvidenceGate {
        pass: false,
        status: "research",
        reason: "has no trained model installed".into(),
    }
}

/// Evaluate a symbol using per-market 7-TF models + verified discovered rules + global fallback,
/// then pass the result through Market-Structure Exits & the Discipline Gate.
#[cfg(not(target_arch = "wasm32"))]
pub fn decide_trade(
    models_dir: &Path,
    symbol: &str,
    mode: &str,
    bars: &[Bar],
    tick: Option<TickSnapshot>,
    discipline_cfg: &DisciplineConfig,
) -> AiTradeDecision {
    let sym = normalize_symbol(symbol);
    let last_close = bars.last().map(|b| b.close).unwrap_or(0.0);
    let entry = tick
        .filter(|t| t.bid > 0.0 && t.ask > 0.0)
        .map(|t| 0.5 * (t.bid + t.ask))
        .unwrap_or(last_close);

    let Some((feats, scale_base)) = extract_mtf_features(bars, tick) else {
        let audit = evaluate_discipline(discipline_cfg, "WAIT", 0.0, 0.0, false);
        return AiTradeDecision {
            symbol: sym,
            mode: mode.into(),
            action: "WAIT".into(),
            raw_signal: "WAIT".into(),
            confidence: 0.0,
            p_buy: 0.333,
            p_sell: 0.333,
            p_flat: 0.334,
            model_used: "insufficient_bars".into(),
            model_params: 0,
            model_unseen_pf: 0.0,
            model_unseen_net_r: 0.0,
            matched_rule: None,
            entry,
            stop_loss: 0.0,
            take_profit: 0.0,
            risk_distance: 0.0,
            rr: 0.0,
            spread_r: 0.0,
            recommended_risk_pct: discipline_cfg.risk_per_trade_pct,
            exit_plan: None,
            timeframe_summary: HashMap::new(),
            top_drivers: Vec::new(),
            discipline: audit,
            explanation: "Waiting for at least 25 closed candles to build strictly causal 7-timeframe structure.".into(),
            hold_minutes: 0,
        };
    };

    // 1) Check verified per-market discovered rules first
    let rules = load_verified_rules(models_dir);
    // Only rules that passed the unseen-data test may fire.
    let matched_rule = rules
        .iter()
        .find(|r| normalize_symbol(&r.symbol) == sym && r.gate().pass && r.matches(&feats))
        .cloned();

    // 2) Use the dedicated per-market 7-TF model when it passed the unseen-data gate,
    //    otherwise the global swing/scalp TradeModel. A failing market model is kept
    //    only when the global model fails too, so the gate then answers WAIT.
    let market_model = load_per_market_model(models_dir, &sym).filter(|m| m.fits(bars));
    let (
        probs,
        drivers,
        model_used,
        model_params,
        model_pf,
        model_r,
        sl_mult,
        tp_mult,
        gate_p,
        gate_g,
        model_gate,
        model_hold,
    ) = {
        let spread_in_scale = tick
            .filter(|t| t.ask > t.bid && scale_base > 0.0)
            .map(|t| (t.ask - t.bid) / scale_base);
        let market_choice = market_model.as_ref().map(|mm| {
            let (p, dr) = mm.predict_bars_and_features(bars, &feats, spread_in_scale);
            let n_params = mm
                .nexus
                .as_ref()
                .map(|n| n.param_count())
                .unwrap_or(mm.params);
            (
                p,
                dr,
                format!("{}:{}", mm.symbol, mm.model_name),
                n_params,
                mm.unseen_pf,
                mm.unseen_net_r,
                mm.sl_mult,
                mm.tp_mult,
                mm.gate_prob,
                mm.gate_gap,
                mm.gate(),
                hold_minutes(mm.horizon_bars, mm.decision_tf_min),
            )
        });
        let global_choice = || {
            let prof = if mode.eq_ignore_ascii_case("scalp") {
                "scalp"
            } else {
                "swing"
            };
            let gpath = models_dir.join(format!("{prof}.json"));
            if let Some(tm) = GLOBAL_MODELS.get(&gpath) {
                if let Some(pr) = tm.predict_bars(bars) {
                    let slm = if prof == "scalp" { 1.8 } else { 1.5 };
                    let tpm = if prof == "scalp" { 2.7 } else { 2.25 };
                    (
                        [pr.p_buy, pr.p_sell, pr.p_flat],
                        Vec::new(),
                        format!("global:{prof}"),
                        tm.nexus
                            .as_ref()
                            .map(|n| n.param_count())
                            .unwrap_or(tm.weights.len() + tm.w1.len() + tm.w2.len() + tm.w3.len()),
                        tm.holdout_pf,
                        tm.holdout_net_r,
                        slm,
                        tpm,
                        tm.gate_prob.unwrap_or(0.45),
                        tm.gate_gap.unwrap_or(0.08),
                        trade_model_gate(
                            tm.holdout_calls,
                            tm.holdout_pf,
                            tm.holdout_net_r,
                            tm.holdout_logloss,
                            tm.baseline_logloss,
                            tm.walk_forward.as_ref(),
                        ),
                        // tools/train_gpu.py: 16 five-minute candles, or 16 hourly ones.
                        hold_minutes(16, if prof == "scalp" { 5 } else { 60 }),
                    )
                } else {
                    (
                        [1.0 / 3.0; 3],
                        Vec::new(),
                        "none".into(),
                        0,
                        0.0,
                        0.0,
                        1.5,
                        2.25,
                        0.45,
                        0.08,
                        no_model_gate(),
                        0,
                    )
                }
            } else {
                (
                    [1.0 / 3.0; 3],
                    Vec::new(),
                    "none".into(),
                    0,
                    0.0,
                    0.0,
                    1.5,
                    2.25,
                    0.45,
                    0.08,
                    no_model_gate(),
                    0,
                )
            }
        };
        match market_choice {
            Some(m) if m.10.pass => m,
            m => {
                let g = global_choice();
                match m {
                    Some(m) if !g.10.pass => m,
                    _ => g,
                }
            }
        }
    };

    // Determine raw directional call from verified rule OR calibrated model gate
    let mut raw_signal = "WAIT".to_string();
    let mut confidence = probs[0].max(probs[1]);
    let mut active_sl_mult = sl_mult;
    let mut active_tp_mult = tp_mult;
    let mut matched_rule_text = None;
    let mut hold_minutes = model_hold;

    if let Some(ref rule) = matched_rule {
        raw_signal = if rule.side.eq_ignore_ascii_case("LONG") {
            "BUY".into()
        } else {
            "SELL".into()
        };
        confidence = rule.unseen_wr;
        active_sl_mult = rule.sl_mult;
        active_tp_mult = rule.tp_mult;
        hold_minutes = self::hold_minutes(rule.horizon_bars, rule.decision_tf_min);
        matched_rule_text = Some(format!(
            "[{} {} | Unseen 2026 PF {:.2}, {:+.1}R] IF {}",
            rule.horizon_tag, rule.side, rule.unseen_pf, rule.unseen_net_r, rule.rule_text
        ));
    } else {
        let mut sorted = probs;
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let top = sorted[2];
        let sec = sorted[1];
        if model_gate.pass && top >= gate_p && (top - sec) >= gate_g {
            if probs[0] >= probs[1] && probs[0] >= probs[2] {
                raw_signal = "BUY".into();
                confidence = probs[0];
            } else if probs[1] >= probs[0] && probs[1] >= probs[2] {
                raw_signal = "SELL".into();
                confidence = probs[1];
            }
        }
    }

    let is_long = raw_signal != "SELL";
    let exit_plan = compute_structure_exits(
        bars,
        entry,
        is_long,
        scale_base,
        active_sl_mult,
        active_tp_mult,
    );
    let stop_loss = exit_plan.sl;
    let take_profit = exit_plan.tp1;
    let risk_dist = (entry - stop_loss).abs().max(1e-9);
    let rr = exit_plan.tp1_rr;
    let live_spread = tick
        .filter(|t| t.bid > 0.0 && t.ask > 0.0)
        .map(|t| (t.ask - t.bid).max(0.0))
        .unwrap_or(0.0);
    let spread_r = live_spread / risk_dist;
    let sl_valid = entry > 0.0 && risk_dist > 0.0 && stop_loss > 0.0 && take_profit > 0.0;
    let discipline = evaluate_discipline(discipline_cfg, &raw_signal, spread_r, rr, sl_valid);
    let final_action = if discipline.allow_execution {
        raw_signal.clone()
    } else {
        "WAIT".into()
    };

    let mut tf_summary = HashMap::new();
    tf_summary.insert("ticks_rate_z".into(), (feats[0] * 100.0).round() / 100.0);
    tf_summary.insert("spread_z".into(), (feats[4] * 100.0).round() / 100.0);
    tf_summary.insert("m1_ret1".into(), (feats[5] * 100.0).round() / 100.0);
    tf_summary.insert("m5_ret1".into(), (feats[10] * 100.0).round() / 100.0);
    tf_summary.insert("m15_ret1".into(), (feats[16] * 100.0).round() / 100.0);
    tf_summary.insert("h1_pos20".into(), (feats[25] * 100.0).round() / 100.0);
    tf_summary.insert("h4_ret4".into(), (feats[27] * 100.0).round() / 100.0);
    tf_summary.insert("h4_pos20".into(), (feats[30] * 100.0).round() / 100.0);
    tf_summary.insert("d1_range_ratio".into(), (feats[34] * 100.0).round() / 100.0);
    tf_summary.insert("d1_pos20".into(), (feats[35] * 100.0).round() / 100.0);
    tf_summary.insert("mtf_align".into(), (feats[36] * 100.0).round() / 100.0);

    let explanation = if let Some(ref rtxt) = matched_rule_text {
        if final_action == "WAIT" {
            format!(
                "Verified rule triggered ({rtxt}), but Discipline Gate blocked execution: {}",
                discipline.blocks.join(" ")
            )
        } else {
            format!(
                "{final_action} {sym} triggered by verified multi-timeframe strategy: {rtxt}. Risk {:.2}R reward with mandatory SL/TP passed all {} discipline checks.",
                rr,
                discipline.checklist.len()
            )
        }
    } else if model_used == "none" {
        format!(
            "WAIT on {sym}: no tested model covers this market or timeframe, so it gives no calls. The chart levels below are for information."
        )
    } else if !model_gate.pass {
        format!(
            "WAIT on {sym}: the {model_used} model is research-only and may not call trades — it {}. Buy {:.1}% / Sell {:.1}% / Flat {:.1}% shown for information.",
            model_gate.reason,
            probs[0] * 100.0,
            probs[1] * 100.0,
            probs[2] * 100.0
        )
    } else if final_action == "WAIT" && raw_signal != "WAIT" {
        format!(
            "Model leaned {raw_signal} ({:.1}% conf via {model_used}), but Discipline Gate blocked execution: {}",
            confidence * 100.0,
            discipline.blocks.join(" ")
        )
    } else if final_action == "WAIT" {
        format!(
            "WAIT on {sym} ({model_used}): Buy {:.1}% / Sell {:.1}% / Flat {:.1}% — no high-conviction edge above the {:.0}% confidence gate. Discipline means protecting capital when there is no clean setup.",
            probs[0] * 100.0,
            probs[1] * 100.0,
            probs[2] * 100.0,
            gate_p * 100.0
        )
    } else {
        let top_note = drivers
            .first()
            .map(|d| format!(" Key driver: {} ({}).", d.feature, d.note))
            .unwrap_or_default();
        format!(
            "{final_action} {sym} ({:.1}% conf via {model_used}, unseen PF {:.2}). Mandatory SL/TP set at {:.2}R.{top_note}",
            confidence * 100.0,
            model_pf,
            rr
        )
    };

    AiTradeDecision {
        symbol: sym,
        mode: mode.into(),
        action: final_action,
        raw_signal,
        confidence: (confidence * 10000.0).round() / 10000.0,
        p_buy: (probs[0] * 10000.0).round() / 10000.0,
        p_sell: (probs[1] * 10000.0).round() / 10000.0,
        p_flat: (probs[2] * 10000.0).round() / 10000.0,
        model_used,
        model_params,
        model_unseen_pf: model_pf,
        model_unseen_net_r: model_r,
        matched_rule: matched_rule_text,
        entry,
        stop_loss,
        take_profit,
        risk_distance: risk_dist,
        rr: (rr * 100.0).round() / 100.0,
        spread_r: (spread_r * 1000.0).round() / 1000.0,
        recommended_risk_pct: discipline_cfg.risk_per_trade_pct,
        exit_plan: Some(exit_plan),
        timeframe_summary: tf_summary,
        top_drivers: drivers,
        discipline,
        explanation,
        hold_minutes,
    }
}

/// The same decision with nobody's own limits in it: the AI's own call, for its track record.
/// One person's losing run or loose limits must not change what the AI is recorded as saying.
pub fn without_personal_limits(mut d: AiTradeDecision) -> AiTradeDecision {
    let sl_valid = d.entry > 0.0 && d.stop_loss > 0.0 && d.take_profit > 0.0;
    d.discipline = evaluate_discipline(
        &DisciplineConfig::default(),
        &d.raw_signal,
        d.spread_r,
        d.rr,
        sl_valid,
    );
    d.action = if d.discipline.allow_execution {
        d.raw_signal.clone()
    } else {
        "WAIT".into()
    };
    d
}

/// How close to a high-impact release the AI gives no call, the same as the engine's own review.
pub const NEWS_HOLD_SECS: f64 = 300.0;

/// Turn a call into WAIT within five minutes of a high-impact release that moves its market.
/// With no calendar the call stands and says the news could not be checked.
#[cfg(not(target_arch = "wasm32"))]
pub fn hold_for_news(
    mut d: AiTradeDecision,
    calendar: Option<&crate::calendar::Calendar>,
    now_secs: f64,
) -> AiTradeDecision {
    if d.action != "BUY" && d.action != "SELL" {
        return d;
    }
    let Some(cal) = calendar else {
        d.explanation
            .push_str(" The news calendar could not be read, so check for big releases yourself.");
        return d;
    };
    let near = cal
        .minutes_to(&d.symbol, true, now_secs)
        .is_some_and(|minutes| minutes * 60.0 <= NEWS_HOLD_SECS);
    if near {
        let why = "High-impact news for this market is within 5 minutes.".to_string();
        d.explanation = format!("WAIT on {}: {why} The model leaned {}.", d.symbol, d.action);
        d.action = "WAIT".into();
        d.discipline.allow_execution = false;
        d.discipline.blocks.push(why);
    }
    d
}

/// Detect a known trading symbol mentioned in a plain-English user question.
pub fn detect_symbol_in_question(q: &str) -> Option<String> {
    let u = q.to_ascii_uppercase();
    let aliases = [
        ("XAUUSD", "XAUUSD"),
        ("GOLD", "XAUUSD"),
        ("XAGUSD", "XAGUSD"),
        ("SILVER", "XAGUSD"),
        ("NAS100", "NAS100"),
        ("NASDAQ", "NAS100"),
        ("US100", "NAS100"),
        ("SPX500", "SPX500"),
        ("SP500", "SPX500"),
        ("S&P", "SPX500"),
        ("GER40", "GER40"),
        ("GER50", "GER40"),
        ("DAX", "GER40"),
        ("UK100", "UK100"),
        ("FTSE", "UK100"),
        ("EURUSD", "EURUSD"),
        ("GBPUSD", "GBPUSD"),
        ("USDJPY", "USDJPY"),
        ("USDCAD", "USDCAD"),
        ("AUDUSD", "AUDUSD"),
        ("EURJPY", "EURJPY"),
        ("GBPJPY", "GBPJPY"),
        ("BTCUSD", "BTCUSD"),
        ("BITCOIN", "BTCUSD"),
        ("ETHUSD", "ETHUSD"),
    ];
    for (needle, sym) in aliases {
        if u.contains(needle) {
            return Some(sym.to_string());
        }
    }
    None
}

/// Plain-English Q&A answering live trade decisions, scalping checks, model stats,
/// discovered strategies, and trading discipline coaching.
#[cfg(not(target_arch = "wasm32"))]
pub fn ask_trading_ai(
    models_dir: &Path,
    question: &str,
    live_decision: Option<AiTradeDecision>,
    discipline_cfg: &DisciplineConfig,
) -> AiAnswer {
    let q_low = question.trim().to_ascii_lowercase();
    let sym = live_decision
        .as_ref()
        .map(|d| d.symbol.clone())
        .or_else(|| detect_symbol_in_question(question));

    let discipline_tip = format!(
        "Discipline Core: cap risk at {:.2}% per trade, stop at {:.1}% daily loss or {} consecutive losses, and never enter without a hard SL/TP.",
        discipline_cfg.risk_per_trade_pct,
        discipline_cfg.max_daily_loss_pct,
        discipline_cfg.max_consecutive_losses
    );

    // 1a) Teach / deterministic code / market-structure exits inquiry
    if q_low.contains("teach")
        || q_low.contains("code")
        || q_low.contains("pine")
        || q_low.contains("deterministic")
        || q_low.contains("exit")
        || q_low.contains("target")
        || q_low.contains("structure")
    {
        let rules = load_verified_rules(models_dir);
        let picked = sym
            .as_deref()
            .and_then(|s| rules.iter().find(|r| normalize_symbol(&r.symbol) == s))
            .or_else(|| rules.first());
        let mut bullets = vec![
            "Market-Structure Stop Loss: anchored beyond the nearest confirmed 3-bar swing + 0.20 ATR wick buffer (never a blind midpoint stop inside liquidity).".into(),
            "TP1 Partial + Breakeven: front-runs the nearest opposing swing high/low or Prior Day High/Low by 0.10 ATR, closes 50%, and moves SL to Breakeven (+0.05R).".into(),
            "TP2 Runner + Structural Trail: targets outer liquidity (>= 2.1R) while trailing behind each newly confirmed 3-bar Higher Low / Lower High.".into(),
        ];
        if let Some(r) = picked {
            let compiled = compile_deterministic_strategy(r);
            bullets.push(format!("Deterministic Lesson — {}", compiled.plain_english));
            bullets.push(format!(
                "Rust Predicate: {}",
                compiled.rust_code.replace('\n', " ")
            ));
        }
        return AiAnswer {
            question: question.to_string(),
            intent: "teach_and_structure_exits".into(),
            symbol: sym,
            answer: "Every AI-discovered multi-timeframe strategy is compiled into auditable, deterministic Pine Script v5 and Rust code — paired with Market-Structure Exits (swing-anchored SL, opposing-structure TP1 front-run + breakeven, and structural swing-trail to TP2). Click any verified strategy's 'Teach & Code' button on the AI Desk to copy the full deterministic Pine Script or Rust code.".into(),
            bullets,
            decision: live_decision,
            discipline_tip,
        };
    }

    // 1) Model status / strategy performance inquiry
    if q_low.contains("model")
        || q_low.contains("strateg")
        || q_low.contains("performing")
        || q_low.contains("best")
        || q_low.contains("rules")
    {
        let cat = list_model_catalogue(models_dir);
        let rules = load_verified_rules(models_dir);
        let mut bullets = Vec::new();
        for r in rules.iter().take(6) {
            bullets.push(format!(
                "{} {} ({}) — Unseen 2026 PF {:.2}, {:+.1}R ({} trades, {:.1}% WR): IF {}",
                r.symbol,
                r.side,
                r.horizon_tag,
                r.unseen_pf,
                r.unseen_net_r,
                r.unseen_calls,
                r.unseen_wr * 100.0,
                r.rule_text
            ));
        }
        for m in cat.iter().filter(|m| m.status == "verified").take(5) {
            bullets.push(format!(
                "{} ({}, {} params) — Unseen PF {:.2}, {:+.1}R ({} calls)",
                m.symbol, m.kind, m.params, m.unseen_pf, m.unseen_net_r, m.unseen_calls
            ));
        }
        return AiAnswer {
            question: question.to_string(),
            intent: "models_and_strategies".into(),
            symbol: sym,
            answer: format!(
                "We currently have {} installed AI models and {} cross-year verified (unseen 2025 + 2026) multi-timeframe rules built from 7 resolutions (ticks, 1m, 5m, 15m, 1h, 4h, 1d) with zero lagging indicators. Lower-capacity linear models and shallow multi-timeframe rules consistently beat deep MLPs out-of-sample.",
                cat.len(),
                rules.len()
            ),
            bullets,
            decision: live_decision,
            discipline_tip,
        };
    }

    // 2) Discipline / tilt / risk sizing inquiry
    if q_low.contains("revenge")
        || q_low.contains("tilt")
        || q_low.contains("lost")
        || q_low.contains("loss")
        || q_low.contains("discipline")
        || q_low.contains("risk")
        || q_low.contains("lot")
        || q_low.contains("size")
    {
        let mut bullets = vec![
            format!(
                "Position sizing formula: Risk $ = Balance × {:.2}%; Lots = Risk $ / (SL distance × tick value).",
                discipline_cfg.risk_per_trade_pct
            ),
            format!(
                "Daily loss circuit breaker: {:.2}% used of {:.2}% cap.",
                discipline_cfg.current_daily_loss_pct, discipline_cfg.max_daily_loss_pct
            ),
            format!(
                "Consecutive loss guard: {}/{} losses today — hitting the cap locks new AI/manual entries so you never revenge-trade.",
                discipline_cfg.current_consecutive_losses, discipline_cfg.max_consecutive_losses
            ),
            "Never widen a stop-loss after entry. If a setup invalidates, take the planned -1R and wait for the next verified A+ edge.".into(),
        ];
        if let Some(ref d) = live_decision {
            bullets.push(format!(
                "Current {} setup: {} | Entry {:.5} | SL {:.5} | TP {:.5} | R:R {:.2} | Discipline score {}/100.",
                d.symbol, d.action, d.entry, d.stop_loss, d.take_profit, d.rr, d.discipline.score
            ));
        }
        return AiAnswer {
            question: question.to_string(),
            intent: "discipline_and_risk".into(),
            symbol: sym,
            answer: "Discipline beats prediction. Every trade in Talyon is sized from your stop-loss distance first, capped at a fixed percentage of equity, and blocked automatically when spreads spike or your daily drawdown/loss-streak guard trips.".into(),
            bullets,
            decision: live_decision,
            discipline_tip,
        };
    }

    // 3) Live symbol / scalp / trade decision question
    if let Some(d) = live_decision {
        let mut bullets = vec![
            format!(
                "Signal: {} (raw: {}, confidence {:.1}%) via {}",
                d.action,
                d.raw_signal,
                d.confidence * 100.0,
                d.model_used
            ),
            format!(
                "Probabilities — Buy {:.1}% | Sell {:.1}% | Flat {:.1}%",
                d.p_buy * 100.0,
                d.p_sell * 100.0,
                d.p_flat * 100.0
            ),
            format!(
                "Plan — Entry {:.5} | SL {:.5} | TP {:.5} ({:.2}R, spread {:.2}R)",
                d.entry, d.stop_loss, d.take_profit, d.rr, d.spread_r
            ),
            format!(
                "Discipline Gate: {}/100 ({})",
                d.discipline.score,
                if d.discipline.allow_execution {
                    "APPROVED"
                } else if d.raw_signal == "WAIT" {
                    "STANDBY — NO EDGE"
                } else {
                    "BLOCKED"
                }
            ),
        ];
        if let Some(ref r) = d.matched_rule {
            bullets.push(format!("Matched verified rule: {r}"));
        }
        for dr in d.top_drivers.iter().take(3) {
            bullets.push(format!(
                "7-TF Driver — {}: {} ({:+.3})",
                dr.feature, dr.note, dr.value
            ));
        }
        return AiAnswer {
            question: question.to_string(),
            intent: "trade_decision".into(),
            symbol: Some(d.symbol.clone()),
            answer: d.explanation.clone(),
            bullets,
            decision: Some(d),
            discipline_tip,
        };
    }

    // 4) General plain-English trading & platform help
    AiAnswer {
        question: question.to_string(),
        intent: "general_coach".into(),
        symbol: sym,
        answer: "Ask me about any market (e.g. 'Should I scalp XAUUSD?', 'Check GER40 / USDJPY / NAS100'), ask 'How are our AI models performing?', or ask about risk sizing and discipline rules. I evaluate live 7-timeframe structure (ticks through 1d) and enforce your Discipline Gate before proposing any trade.".into(),
        bullets: vec![
            "Try: 'Should I trade GER40 right now?'".into(),
            "Try: 'Check USDJPY and NAS100 scalps'".into(),
            "Try: 'Which AI strategies work best on unseen 2026 data?'".into(),
            "Try: 'How much lot size should I risk with a 2% daily cap?'".into(),
        ],
        decision: None,
        discipline_tip,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_bars(n: usize) -> Vec<Bar> {
        let mut out = Vec::with_capacity(n);
        let mut p: f64 = 2650.0;
        for i in 0..n {
            let drift = if i % 11 < 6 { 0.8 } else { -0.5 };
            let o = p;
            let c = p + drift;
            let h = o.max(c) + 1.2;
            let l = o.min(c) - 1.1;
            out.push(Bar {
                time: 1_750_000_000 + (i as i64) * 900,
                open: o,
                high: h,
                low: l,
                close: c,
                volume: 120.0 + (i % 15) as f64 * 10.0,
            });
            p = c;
        }
        out
    }

    #[test]
    fn extracts_38_finite_causal_mtf_features() {
        let bars = synth_bars(240);
        let (feats, scale) = extract_mtf_features(&bars, None).expect("features");
        assert_eq!(feats.len(), MTF_FEATURES);
        assert!(scale > 0.0);
        assert!(feats.iter().all(|v| v.is_finite()));
    }

    /// A rule that won 40 of 100 unseen trades was shown as 52% sure.
    #[test]
    fn a_rules_confidence_is_its_own_win_rate() {
        let dir = std::env::temp_dir().join(format!("talyon-rule-wr-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("markets")).unwrap();
        let mut rule = builtin_verified_rules().into_iter().find(|r| r.gate().pass).unwrap();
        rule.symbol = "TESTUSD".into();
        rule.unseen_wr = 0.40;
        rule.conditions = vec![RuleCondition { feature_idx: 4, feature: "spread_z".into(), op: ">".into(), threshold: -9.0 }];
        let file = serde_json::json!({"schema": "t", "verified_rules": [rule]});
        std::fs::write(dir.join("markets/discovered_rules.json"), file.to_string()).unwrap();
        let d = decide_trade(&dir, "TESTUSD", "auto", &synth_bars(240), None, &DisciplineConfig::default());
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(d.matched_rule.is_some());
        assert_eq!(d.confidence, 0.40);
    }

    #[test]
    fn discipline_gate_blocks_revenge_trading_and_wide_spread() {
        let cfg = DisciplineConfig {
            current_consecutive_losses: 3,
            max_consecutive_losses: 3,
            ..Default::default()
        };
        let audit = evaluate_discipline(&cfg, "BUY", 0.35, 1.5, true);
        assert!(!audit.allow_execution);
        assert!(!audit.consecutive_loss_ok);
        assert!(!audit.spread_ok);
        assert!(audit.blocks.len() >= 2);
    }

    #[test]
    fn symbol_detection_handles_plain_english_aliases() {
        assert_eq!(
            detect_symbol_in_question("Should I scalp gold now?"),
            Some("XAUUSD".into())
        );
        assert_eq!(
            detect_symbol_in_question("Check DAX and FTSE"),
            Some("GER40".into())
        );
        assert_eq!(
            detect_symbol_in_question("Any setup on nasdaq?"),
            Some("NAS100".into())
        );
    }

    #[test]
    fn evidence_gate_needs_enough_profitable_unseen_trades() {
        // Live hub figures, Dec 2026: USDCAD passes, AUDUSD and UK100 do not.
        assert!(evidence_gate(66, 1.13, 5.1, &[6, 10], None).pass);
        let audusd = evidence_gate(1183, 0.70, -239.6, &[0, 10], None);
        assert!(!audusd.pass);
        assert_eq!(audusd.status, "research");
        assert!(!evidence_gate(18, 1.21, 1.8, &[1, 1], None).pass);
        let eurusd = evidence_gate(1082, 1.0, 0.26, &[4, 10], None);
        assert!(!eurusd.pass);
        assert_eq!(eurusd.status, "watch");
        assert!(!evidence_gate(200, 1.3, 20.0, &[3, 10], None).pass);
    }

    #[test]
    fn walk_forward_folds_override_the_single_holdout() {
        let fold = |net_r: f64, gw: f64, gl: f64| WalkForwardFold {
            label: String::new(),
            calls: 40,
            net_r,
            pf: gw / gl,
            gross_win: gw,
            gross_loss: gl,
        };
        let good = WalkForward {
            folds: vec![
                fold(6.0, 30.0, 24.0),
                fold(4.0, 28.0, 24.0),
                fold(-1.0, 22.0, 23.0),
            ],
        };
        // A losing single holdout is ignored once walk-forward years exist.
        assert!(evidence_gate(10, 0.5, -3.0, &[], Some(&good)).pass);
        let bad = WalkForward {
            folds: vec![
                fold(12.0, 40.0, 28.0),
                fold(-1.0, 22.0, 23.0),
                fold(-1.0, 22.0, 23.0),
            ],
        };
        let g = evidence_gate(500, 1.5, 50.0, &[10, 10], Some(&bad));
        assert!(!g.pass);
        assert!(g.reason.contains("1 of 3 unseen years"), "{}", g.reason);
    }

    fn write_model(dir: &Path, sym: &str, calls: usize, pf: f64, net_r: f64) {
        let mkt = dir.join("markets");
        std::fs::create_dir_all(&mkt).unwrap();
        // Weights that always lean hard to BUY, so only the gate can say WAIT.
        let weights = vec![0.0; 3 * MTF_FEATURES];
        let m = serde_json::json!({
            "symbol": sym, "mean": vec![0.0; MTF_FEATURES], "std": vec![1.0; MTF_FEATURES],
            "weights": weights, "bias": [4.0, 0.0, 0.0], "model_name": "test",
            "decision_tf_min": 15,
            "unseen_calls": calls, "unseen_pf": pf, "unseen_net_r": net_r,
            "unseen_months_pos": [6, 10],
        });
        std::fs::write(mkt.join(format!("{sym}.json")), m.to_string()).unwrap();
        std::fs::write(
            mkt.join("discovered_rules.json"),
            r#"{"schema":"t","verified_rules":[{"symbol":"NONE","side":"LONG","rule_text":"x","conditions":[]}]}"#,
        )
        .unwrap();
    }

    #[test]
    fn a_call_is_held_back_around_big_news_for_its_market() {
        let call = |symbol: &str| {
            let cfg = DisciplineConfig::default();
            let mut d = decide_trade(Path::new("none"), symbol, "auto", &[], None, &cfg);
            d.action = "BUY".into();
            d.discipline.allow_execution = true;
            d
        };
        let cal = crate::calendar::Calendar {
            events: vec![crate::calendar::Event {
                name: "CPI".into(),
                currency: "USD".into(),
                importance: "high".into(),
                timestamp: 1_000.0,
                ..Default::default()
            }],
            updated_ts: 0.0,
        };
        for now in [701.0, 1_000.0, 1_299.0] {
            let d = hold_for_news(call("XAUUSD"), Some(&cal), now);
            assert_eq!(d.action, "WAIT", "{now}");
            assert!(!d.discipline.allow_execution);
        }
        assert_eq!(
            hold_for_news(call("XAUUSD"), Some(&cal), 600.0).action,
            "BUY"
        );
        assert_eq!(
            hold_for_news(call("EURGBP"), Some(&cal), 1_000.0).action,
            "BUY"
        );
        let blind = hold_for_news(call("XAUUSD"), None, 1_000.0);
        assert_eq!(blind.action, "BUY");
        assert!(blind.explanation.contains("could not be read"));
    }

    #[test]
    fn a_market_model_answers_only_on_its_own_candles() {
        let tmp = std::env::temp_dir().join(format!("mm-fits-{}", std::process::id()));
        write_model(&tmp, "USDCAD", 66, 1.13, 5.1);
        let cfg = DisciplineConfig::default();
        let mut bars = synth_bars(240);
        assert_eq!(decide_trade(&tmp, "USDCAD", "auto", &bars, None, &cfg).raw_signal, "BUY");
        for (i, b) in bars.iter_mut().enumerate() {
            b.time = 1_750_000_000 + i as i64 * 300;
        }
        let d = decide_trade(&tmp, "USDCAD", "scalp", &bars, None, &cfg);
        assert_eq!(d.raw_signal, "WAIT");
        assert!(d.explanation.contains("no tested model covers this market or timeframe"), "{}", d.explanation);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_model_that_failed_unseen_data_only_waits() {
        let tmp = std::env::temp_dir().join(format!("mm-gate-{}", std::process::id()));
        let bars = synth_bars(240);
        let cfg = DisciplineConfig::default();
        write_model(&tmp, "AUDUSD", 1183, 0.70, -239.6);
        let d = decide_trade(&tmp, "AUDUSD", "auto", &bars, None, &cfg);
        assert_eq!(d.raw_signal, "WAIT");
        assert_eq!(d.action, "WAIT");
        assert!(d.explanation.contains("research-only"), "{}", d.explanation);
        assert!(d.p_buy > 0.9);
        write_model(&tmp, "USDCAD", 66, 1.13, 5.1);
        let d = decide_trade(&tmp, "USDCAD", "auto", &bars, None, &cfg);
        assert_eq!(d.raw_signal, "BUY");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn the_ais_own_call_ignores_the_askers_losing_run() {
        let tmp = std::env::temp_dir().join(format!("mm-own-{}", std::process::id()));
        write_model(&tmp, "USDCAD", 66, 1.13, 5.1);
        let mut mine = DisciplineConfig {
            current_consecutive_losses: 9,
            min_rr: 0.0,
            ..DisciplineConfig::default()
        };
        let bars = synth_bars(240);
        let d = decide_trade(&tmp, "USDCAD", "auto", &bars, None, &mine);
        let plain = decide_trade(
            &tmp,
            "USDCAD",
            "auto",
            &bars,
            None,
            &DisciplineConfig::default(),
        );
        assert_eq!((d.raw_signal.as_str(), d.action.as_str()), ("BUY", "WAIT"));
        assert_eq!(without_personal_limits(d.clone()).action, plain.action);
        // Nor does loosening the limits turn a held call into one.
        mine.current_consecutive_losses = 0;
        let mut wide = decide_trade(&tmp, "USDCAD", "auto", &bars, None, &mine);
        wide.spread_r = 5.0;
        assert_eq!(without_personal_limits(wide).action, "WAIT");
        assert!(d.hold_minutes >= 15, "{}", d.hold_minutes);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_failing_market_model_falls_back_to_a_passing_global_model() {
        let tmp = std::env::temp_dir().join(format!("mm-fallback-{}", std::process::id()));
        let bars = synth_bars(240);
        let cfg = DisciplineConfig::default();
        write_model(&tmp, "AUDUSD", 1183, 0.70, -239.6);
        let n = crate::trade_model::FEATURES;
        let global = |calls: usize, pf: f64, net: f64| {
            serde_json::json!({
                "mean": vec![0.0; n], "std": vec![1.0; n], "weights": vec![0.0; 3 * n],
                "bias": [4.0, 0.0, 0.0], "profile": "swing", "samples": 1000, "holdout": 400,
                "holdout_calls": calls, "holdout_pf": pf, "holdout_net_r": net,
                "holdout_logloss": 1.0, "baseline_logloss": 1.05
            })
            .to_string()
        };
        std::fs::write(tmp.join("swing.json"), global(486, 1.152, 37.2)).unwrap();
        let d = decide_trade(&tmp, "AUDUSD", "auto", &bars, None, &cfg);
        assert_eq!(d.model_used, "global:swing");
        assert_eq!(d.raw_signal, "BUY");
        // A global model that also fails keeps the market model, which only waits.
        std::fs::write(tmp.join("swing.json"), global(486, 0.80, -50.0)).unwrap();
        let d = decide_trade(&tmp, "AUDUSD", "auto", &bars, None, &cfg);
        assert!(d.model_used.starts_with("AUDUSD"), "{}", d.model_used);
        assert_eq!(d.raw_signal, "WAIT");
        // A global model whose single holdout passed, but whose year-by-year
        // walk-forward lost money, keeps the market model too.
        let mut v: serde_json::Value = serde_json::from_str(&global(486, 1.152, 37.2)).unwrap();
        let fold = |label: &str, calls: usize, net: f64, gw: f64, gl: f64| {
            serde_json::json!({"label": label, "calls": calls, "net_r": net,
                               "gross_win": gw, "gross_loss": gl})
        };
        v["walk_forward"] = serde_json::json!({"folds": [
            fold("2022", 630, -30.6, 340.0, 370.6),
            fold("2023", 228, 31.6, 144.0, 112.4),
            fold("2024", 621, -16.7, 330.0, 346.7),
        ]});
        assert!(!global_gate(&v).pass);
        std::fs::write(tmp.join("swing.json"), v.to_string()).unwrap();
        let d = decide_trade(&tmp, "AUDUSD", "auto", &bars, None, &cfg);
        assert!(d.model_used.starts_with("AUDUSD"), "{}", d.model_used);
        assert_eq!(d.raw_signal, "WAIT");
        // Folds that hold up let it trade again.
        v["walk_forward"] = serde_json::json!({"folds": [
            fold("2022", 300, 30.0, 200.0, 170.0),
            fold("2023", 300, 25.0, 190.0, 165.0),
            fold("2024", 300, -5.0, 160.0, 165.0),
        ]});
        assert!(global_gate(&v).pass, "{}", global_gate(&v).reason);
        std::fs::write(tmp.join("swing.json"), v.to_string()).unwrap();
        let d = decide_trade(&tmp, "AUDUSD", "auto", &bars, None, &cfg);
        assert_eq!(d.model_used, "global:swing");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_rule_that_failed_unseen_data_never_fires() {
        // The built-in GER40 rule: 123 unseen trades, PF 1.31, 8 of 11 months up.
        let mut rule = builtin_verified_rules().remove(0);
        assert!(rule.gate().pass);
        rule.unseen_calls = 15;
        assert!(!rule.gate().pass);
        rule.unseen_calls = 123;
        assert!(rule.gate().pass);
    }

    #[test]
    fn structure_exits_and_deterministic_code_compile_cleanly() {
        let bars = synth_bars(120);
        let entry = bars.last().unwrap().close;
        let plan = compute_structure_exits(&bars, entry, true, 1.5, 1.5, 2.25);
        assert!(plan.sl < entry);
        assert!(plan.tp1 > entry);
        assert!(plan.tp2 > plan.tp1);
        assert!(plan.tp1_rr >= 1.25);
        let rules = builtin_verified_rules();
        let code = compile_deterministic_strategy(&rules[0]);
        assert!(code.pine_script.contains("strategy("));
        assert!(code.rust_code.contains("pub fn signal_ger40_long"));
    }

    #[test]
    fn per_market_model_executes_embedded_nexus_v4_kernel_and_vol_gate() {
        let f = MTF_FEATURES;
        let d = 4;
        let ff = 8;
        let k = 4;
        let mut sign_mask = vec![1.0; f];
        sign_mask[1] = -1.0;
        sign_mask[10] = -1.0;
        let mut w_skip = vec![0.0; 3 * f];
        w_skip[1] = 1.2;
        w_skip[f + 1] = -1.2;
        let kernel = crate::nexus_kernel::NexusKernel {
            feat_dim: f,
            d_model: d,
            ffn_dim: ff,
            max_loops: k,
            sign_mask,
            elastic_min_prob: 0.34,
            max_spread_to_vol: 0.4,
            temperature: 1.0,
            vol_in_log1p_scale: false,
            w_in: vec![0.02; d * f],
            b_in: vec![0.0; d],
            ln_in_g: vec![1.0; d],
            ln_in_b: vec![0.0; d],
            engram: Some(crate::nexus_kernel::EngramMemory {
                groups: vec![vec![1, 2, 5, 10], vec![16, 21, 26, 31]],
                seeds: vec![131, 257],
                table_size: 16,
                embed_dim: d,
                tables: vec![0.03; 2 * 16 * d],
                gate_bias: vec![-0.3, -0.3],
                mem_scale: 1.0,
            }),
            temporal_engram: None,
            temporal_gdp: None,
            cheby_kan: None,
            gbdt: None,
            loop_emb: vec![0.0; k * d],
            w_reinject: vec![0.01; d * d],
            ln_loop_g: vec![1.0; d],
            ln_loop_b: vec![0.0; d],
            w_ff1: vec![0.02; ff * d],
            b_ff1: vec![0.0; ff],
            w_ff2: vec![0.02; d * ff],
            b_ff2: vec![0.0; d],
            w_seam: vec![0.01; d * 2 * d],
            b_seam: vec![-1.5; d],
            ln_out_g: vec![1.0; d],
            ln_out_b: vec![0.0; d],
            w_out: vec![0.05; 3 * d],
            b_out: vec![0.0; 3],
            w_skip: w_skip.clone(),
            b_skip: vec![0.0; 3],
            w_vol: vec![0.2; d],
            b_vol: 0.5,
            w_vol_skip: vec![0.0; f],
            extra_members: Vec::new(),
        };
        let mm = PerMarketModel {
            symbol: "XAUUSD".into(),
            schema: "talyon-nexus-v4".into(),
            horizon_tag: "nexus_15m_1.5R".into(),
            decision_tf_min: 15,
            horizon_bars: 16,
            sl_mult: 1.5,
            tp_mult: 2.25,
            gate_prob: 0.42,
            gate_gap: 0.06,
            model_name: "NexusV4".into(),
            kind: "nexus_v4".into(),
            active_features: f,
            params: kernel.param_count(),
            mean: vec![0.0; f],
            std: vec![1.0; f],
            weights: w_skip,
            bias: vec![0.0; 3],
            samples_train: 10_000,
            samples_val: 2_000,
            samples_unseen: 2_000,
            unseen_logloss: 1.01,
            baseline_logloss: 1.09,
            unseen_calls: 120,
            unseen_win_rate: 0.52,
            unseen_net_r: 22.0,
            unseen_pf: 1.28,
            unseen_max_dd: 6.0,
            unseen_months_pos: vec![8, 12],
            unseen_weeks_pos: vec![30, 50],
            unseen_days_pos: vec![120, 200],
            walk_forward: None,
            nexus: Some(kernel),
            exit_policy: None,
        };
        let mut feats = [0.0; MTF_FEATURES];
        feats[1] = 1.5;
        let (p_ok, drivers) = mm.predict_features_with_spread(&feats, Some(0.1));
        assert!(p_ok[0] > p_ok[1] && p_ok[0] > 0.5, "buy prob {:?}", p_ok);
        assert!(!drivers.is_empty());
        let (p_blocked, _) = mm.predict_features_with_spread(&feats, Some(5.0));
        assert!(p_blocked[2] > 0.65, "vol-spread gate should block to flat: {:?}", p_blocked);
    }
}
