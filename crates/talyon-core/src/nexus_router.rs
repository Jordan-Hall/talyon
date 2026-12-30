//! Unified **Nexus-MoE Meta-Router** (`NexusRouter`) — ONE System-1 AI front-door model
//! routing dynamically to Talyon's verified trading specialists.
//!
//! Architecture (100% own weights, zero external APIs, pure Rust `wasm32` + Mobile + Server):
//! - Encodes a 16-dimensional **Regime & Context State** (`vol_ratio`, `trend_eff`, `fracdiff`,
//!   `spread_to_atr`, `l2_toxicity`, `vix_z`, `yield_curve_10y2y`, `hy_credit_spread`,
//!   `asset_class_onehot[4]`, `native_evidence_pass`, `native_drift_scale`, `peer_evidence_pass`,
//!   `has_l2_book`).
//! - Evaluates a learned **2-layer Softmax Sparse Gating Network** (`data/models/nexus_router.json`,
//!   with an analytical zero-overfit prior fallback if weights are not yet loaded) over 6 experts:
//!   - `S0`: Native Per-Market Nexus v6 Specialist (symbol's own trained model)
//!   - `S1`: Zero-Shot Cross-Market Peer Specialist (verified sibling transfer when gated)
//!   - `S2`: Macro / Stock-Index Futures Regime Specialist (28f QLIKE + FRED macro)
//!   - `S3`: L2 Orderbook HFT Microstructure Specialist (toxic-flow shield + OFI/CVD)
//!   - `S4`: 50-Stock Cross-Sectional Alpha Ranker Specialist (ChebyKAN equity ranking)
//!   - `S5`: **Abstain / Cash Expert** ("WAIT" when entropy is high, spreads blow out, L2 is toxic,
//!     or `LiveDriftGuard` detects live post-settlement decay!)
//! - Fuses Top-K specialist calibrated probabilities, selects the optimal `HybridExitMode`,
//!   checks `PortfolioRiskAllocator` correlated heat, and optionally delegates explanation to
//!   the local `TradeLM v5` specialist.

use crate::market_models::{CrossAssetContext, PerMarketModel, normalize_symbol};
use crate::model::Bar;
use crate::portfolio_risk::{DriftReport, DriftStatus, HybridExitMode, select_hybrid_exit_mode};
use serde::{Deserialize, Serialize};

pub const ROUTER_FEAT_DIM: usize = 16;
pub const NUM_EXPERTS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpertId {
    NativeMarketV6 = 0,
    ZeroShotPeer = 1,
    MacroFuturesV2 = 2,
    OrderflowHftL2 = 3,
    CrossSectionalEquity = 4,
    AbstainCash = 5,
}

impl ExpertId {
    pub const ALL: [ExpertId; NUM_EXPERTS] = [
        ExpertId::NativeMarketV6,
        ExpertId::ZeroShotPeer,
        ExpertId::MacroFuturesV2,
        ExpertId::OrderflowHftL2,
        ExpertId::CrossSectionalEquity,
        ExpertId::AbstainCash,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::NativeMarketV6 => "native_market_v6",
            Self::ZeroShotPeer => "zero_shot_peer",
            Self::MacroFuturesV2 => "macro_futures_v2",
            Self::OrderflowHftL2 => "orderflow_hft_l2",
            Self::CrossSectionalEquity => "cross_sectional_equity",
            Self::AbstainCash => "abstain_cash",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetClass {
    Crypto,
    Fx,
    IndexFutures,
    Equity,
}

pub fn classify_asset(symbol: &str) -> AssetClass {
    let s = normalize_symbol(symbol);
    if matches!(
        s.as_str(),
        "BTCUSD" | "ETHUSD" | "SOLUSD" | "BNBUSD" | "LINKUSD" | "AVAXUSD" | "XRPUSD"
    ) || s.ends_with("USDT")
    {
        AssetClass::Crypto
    } else if matches!(
        s.as_str(),
        "SPX500"
            | "NAS100"
            | "GER40"
            | "UK100"
            | "US30"
            | "ES_F"
            | "NQ_F"
            | "YM_F"
            | "RTY_F"
            | "SPY"
            | "QQQ"
            | "DIA"
            | "IWM"
            | "XLI"
            | "XLF"
    ) {
        AssetClass::IndexFutures
    } else if s.len() == 6
        && (s.ends_with("USD")
            || s.ends_with("JPY")
            || s.ends_with("CAD")
            || s.ends_with("CHF")
            || s.ends_with("GBP")
            || s.ends_with("AUD")
            || s.starts_with("XAU")
            || s.starts_with("XAG"))
    {
        AssetClass::Fx
    } else {
        AssetClass::Equity
    }
}

/// Verified zero-shot peer specialist mapping backed by strictly unseen OOD validation
/// (`build/unseen_rust_results.json` & `build/unseen_sf2_results.json`).
pub fn verified_zero_shot_peer(symbol: &str) -> Option<&'static str> {
    let s = normalize_symbol(symbol);
    match s.as_str() {
        "SOLUSD" | "LINKUSD" | "BNBUSD" => Some("BTCUSD"),
        "CADJPY" => Some("GBPJPY"),
        "NZDUSD" => Some("AUDUSD"),
        "XLI" => Some("YM_F"),
        "AAPL" | "AMZN" | "AVGO" | "CRM" => Some("MSFT"),
        _ => None,
    }
}

/// Optional live context fed to the Meta-Router alongside closed OHLCV bars.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RouterContext {
    #[serde(default)]
    pub spread_price: Option<f64>,
    #[serde(default)]
    pub l2_toxicity: Option<f64>,
    #[serde(default)]
    pub l2_probs: Option<[f64; 3]>,
    #[serde(default)]
    pub vix_z: f64,
    #[serde(default)]
    pub yield_curve_10y2y: f64,
    #[serde(default)]
    pub hy_credit_spread: f64,
    #[serde(default)]
    pub equity: f64,
    #[serde(default)]
    pub lot_step: f64,
    #[serde(default)]
    pub cross_sectional_z: Option<f64>,
    /// The tests of the order-book and stock-ranking models behind the two readings above.
    #[serde(default)]
    pub l2_evidence: Option<crate::evidence::Evidence>,
    #[serde(default)]
    pub ranker_evidence: Option<crate::evidence::Evidence>,
}

/// One specialist's contribution inside a routed decision.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutedSpecialistVote {
    pub expert: ExpertId,
    pub expert_name: String,
    pub model_id: String,
    pub gate_weight: f64,
    pub available: bool,
    pub evidence_pass: bool,
    pub probs: [f64; 3],
    pub pred_vol: f64,
    pub note: String,
}

/// Unified front-door routing decision returned by `NexusRouter`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutedDecision {
    pub symbol: String,
    pub asset_class: AssetClass,
    pub action: String,
    pub probs: [f64; 3],
    pub confidence: f64,
    pub abstain_weight: f64,
    pub primary_expert: String,
    pub pred_vol: f64,
    pub regime_label: String,
    pub recommended_exit_mode: HybridExitMode,
    pub risk_multiplier: f64,
    pub router_version: String,
    pub specialists: Vec<RoutedSpecialistVote>,
    pub rationale: String,
}

/// Learned 2-layer gating network weights (`16 -> H -> 6`) serialized to `data/models/nexus_router.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexusRouterWeights {
    pub version: String,
    pub feat_dim: usize,
    pub hidden_dim: usize,
    pub num_experts: usize,
    pub temperature: f64,
    pub mean: Vec<f64>,
    pub std: Vec<f64>,
    /// `hidden_dim * feat_dim`
    pub w1: Vec<f64>,
    pub b1: Vec<f64>,
    /// `num_experts * hidden_dim`
    pub w2: Vec<f64>,
    pub b2: Vec<f64>,
    /// Optional direct skip `num_experts * feat_dim`
    #[serde(default)]
    pub w_skip: Vec<f64>,
    #[serde(default)]
    pub top_k: usize,
    #[serde(default)]
    pub abstain_threshold: f64,
    #[serde(default)]
    pub gate_prob: f64,
    #[serde(default)]
    pub gate_gap: f64,
}

impl Default for NexusRouterWeights {
    /// Principled analytical MoE prior matching empirically validated specialist strengths
    /// (zero-overfit baseline before or alongside learned out-of-fold router weights).
    fn default() -> Self {
        let mut w_skip = vec![0.0; NUM_EXPERTS * ROUTER_FEAT_DIM];
        // Feature layout (16):
        //  0: vol_ratio_z      1: trend_eff       2: fracdiff_abs     3: spread_to_atr
        //  4: l2_toxicity      5: vix_z           6: yc_10y2y         7: hy_spread_z
        //  8: is_crypto        9: is_fx          10: is_idx_fut      11: is_equity
        // 12: native_pass     13: drift_scale    14: peer_pass       15: has_l2
        //
        // S0 (NativeMarketV6): strongly favored when native specialist passes evidence gate & healthy drift
        w_skip[0 * ROUTER_FEAT_DIM + 12] = 3.2;
        w_skip[0 * ROUTER_FEAT_DIM + 13] = 1.4;
        w_skip[0 * ROUTER_FEAT_DIM + 1] = 0.5;
        w_skip[0 * ROUTER_FEAT_DIM + 3] = -2.2;
        w_skip[0 * ROUTER_FEAT_DIM + 4] = -1.8;

        // S1 (ZeroShotPeer): active when peer specialist passes and native doesn't dominate
        w_skip[1 * ROUTER_FEAT_DIM + 14] = 2.4;
        w_skip[1 * ROUTER_FEAT_DIM + 12] = -1.8;
        w_skip[1 * ROUTER_FEAT_DIM + 13] = 0.8;
        w_skip[1 * ROUTER_FEAT_DIM + 3] = -2.0;

        // S2 (MacroFuturesV2): favored on IndexFutures & Equities when macro vol/rates active
        w_skip[2 * ROUTER_FEAT_DIM + 10] = 1.6;
        w_skip[2 * ROUTER_FEAT_DIM + 11] = 1.2;
        w_skip[2 * ROUTER_FEAT_DIM + 5] = 0.4;
        w_skip[2 * ROUTER_FEAT_DIM + 6] = 0.3;

        // S3 (OrderflowHftL2): favored when live L2 orderbook feed is attached (especially crypto)
        w_skip[3 * ROUTER_FEAT_DIM + 15] = 2.6;
        w_skip[3 * ROUTER_FEAT_DIM + 8] = 0.8;
        w_skip[3 * ROUTER_FEAT_DIM + 4] = -2.5; // toxic book -> shift to Abstain!

        // S4 (CrossSectionalEquity): favored on equities with cross-sectional alpha rank
        w_skip[4 * ROUTER_FEAT_DIM + 11] = 2.2;
        w_skip[4 * ROUTER_FEAT_DIM + 1] = 0.4;

        // S5 (AbstainCash): surges on wide spread, L2 toxicity, missing verified edge, or drift decay
        w_skip[5 * ROUTER_FEAT_DIM + 3] = 3.5;
        w_skip[5 * ROUTER_FEAT_DIM + 4] = 3.8;
        w_skip[5 * ROUTER_FEAT_DIM + 5] = 0.6;
        w_skip[5 * ROUTER_FEAT_DIM + 7] = 0.7;
        w_skip[5 * ROUTER_FEAT_DIM + 12] = -2.0;
        w_skip[5 * ROUTER_FEAT_DIM + 13] = -2.4;
        w_skip[5 * ROUTER_FEAT_DIM + 14] = -1.2;

        Self {
            version: "nexus_moe_router_v1_prior".into(),
            feat_dim: ROUTER_FEAT_DIM,
            hidden_dim: 0,
            num_experts: NUM_EXPERTS,
            temperature: 1.0,
            mean: vec![0.0; ROUTER_FEAT_DIM],
            std: vec![1.0; ROUTER_FEAT_DIM],
            w1: Vec::new(),
            b1: Vec::new(),
            w2: Vec::new(),
            b2: vec![-0.4, -0.6, -0.8, -1.2, -0.9, 1.1],
            w_skip,
            top_k: 3,
            abstain_threshold: 0.48,
            gate_prob: 0.44,
            gate_gap: 0.06,
        }
    }
}

/// Candidate specialist outputs collected before the Router computes sparse MoE gates.
#[derive(Debug, Clone, Default)]
pub struct SpecialistPool<'a> {
    pub native_model: Option<&'a PerMarketModel>,
    pub peer_model: Option<&'a PerMarketModel>,
    pub macro_model: Option<&'a PerMarketModel>,
    pub peer1_bars: Option<&'a [Bar]>,
    pub peer2_bars: Option<&'a [Bar]>,
    pub drift_report: Option<DriftReport>,
}

/// Extract the 16-dimensional strictly causal regime & meta-routing feature vector.
pub fn extract_router_features(
    symbol: &str,
    bars: &[Bar],
    ctx: &RouterContext,
    native_pass: bool,
    drift_scale: f64,
    peer_pass: bool,
) -> ([f64; ROUTER_FEAT_DIM], f64, String) {
    let n = bars.len();
    let mut f = [0.0f64; ROUTER_FEAT_DIM];
    let mut atr14 = 0.0;
    let mut vol_ratio = 1.0;
    let mut eff = 0.0;

    if n >= 30 {
        let mut tr = vec![0.0; n];
        for i in 1..n {
            let pc = bars[i - 1].close;
            tr[i] = (bars[i].high - bars[i].low)
                .max((bars[i].high - pc).abs())
                .max((bars[i].low - pc).abs());
        }
        let s14: f64 = tr[n - 14..n].iter().sum();
        atr14 = (s14 / 14.0).max(1e-9);
        let long_w = n.min(60);
        let slong: f64 = tr[n - long_w..n].iter().sum();
        let atr_long = (slong / long_w as f64).max(1e-9);
        vol_ratio = (atr14 / atr_long).clamp(0.25, 4.0);

        let w = 20usize.min(n - 1);
        let net_move = (bars[n - 1].close - bars[n - 1 - w].close).abs();
        let path_len: f64 = (n - w..n)
            .map(|i| (bars[i].close - bars[i - 1].close).abs())
            .sum();
        eff = (net_move / path_len.max(1e-9)).clamp(0.0, 1.0);

        // FracDiff d=0.40 magnitude on last 24 cumulative normalized returns
        let mut cum = vec![0.0; 24];
        let start = n.saturating_sub(24);
        for k in 0..(n - start) {
            let idx = start + k;
            let dr = if idx > 0 {
                (bars[idx].close - bars[idx - 1].close) / atr14
            } else {
                0.0
            };
            cum[k] = if k == 0 { dr } else { cum[k - 1] + dr };
        }
        let fd = crate::nexus_kernel::fractional_diff_last(&cum, 0.40, 20.min(cum.len()));
        f[2] = (fd.abs() / 3.0).clamp(0.0, 3.0);
    }

    let spread_to_atr = ctx
        .spread_price
        .filter(|&s| s > 0.0 && atr14 > 0.0)
        .map(|s| (s / atr14).clamp(0.0, 2.0))
        .unwrap_or(0.0);

    let ac = classify_asset(symbol);
    f[0] = (vol_ratio.ln()).clamp(-1.5, 1.5);
    f[1] = eff;
    f[3] = spread_to_atr;
    f[4] = ctx.l2_toxicity.unwrap_or(0.0).clamp(0.0, 1.0);
    f[5] = ctx.vix_z.clamp(-3.0, 4.0);
    f[6] = ctx.yield_curve_10y2y.clamp(-2.0, 3.0);
    f[7] = ((ctx.hy_credit_spread - 3.8) / 1.5).clamp(-2.0, 4.0);
    f[8] = if ac == AssetClass::Crypto { 1.0 } else { 0.0 };
    f[9] = if ac == AssetClass::Fx { 1.0 } else { 0.0 };
    f[10] = if ac == AssetClass::IndexFutures {
        1.0
    } else {
        0.0
    };
    f[11] = if ac == AssetClass::Equity { 1.0 } else { 0.0 };
    f[12] = if native_pass { 1.0 } else { 0.0 };
    f[13] = drift_scale.clamp(0.0, 1.0);
    f[14] = if peer_pass { 1.0 } else { 0.0 };
    f[15] = if ctx.l2_probs.is_some() { 1.0 } else { 0.0 };

    let regime_label = if f[4] >= 0.70 {
        "toxic_l2_flow"
    } else if spread_to_atr >= 0.35 {
        "wide_spread_illiquid"
    } else if vol_ratio >= 1.45 {
        if eff >= 0.35 {
            "high_vol_breakout"
        } else {
            "high_vol_chop"
        }
    } else if eff >= 0.40 {
        "clean_trend"
    } else {
        "balanced_range"
    };

    (f, vol_ratio, regime_label.to_string())
}

impl NexusRouterWeights {
    /// Compute sparse Top-K softmax expert routing weights given 16-dim router features and
    /// an availability mask (`available[5]` = AbstainCash is always true).
    pub fn route_weights(
        &self,
        feats: &[f64; ROUTER_FEAT_DIM],
        available: &[bool; NUM_EXPERTS],
    ) -> [f64; NUM_EXPERTS] {
        let mut x = [0.0f64; ROUTER_FEAT_DIM];
        for j in 0..ROUTER_FEAT_DIM {
            let m = self.mean.get(j).copied().unwrap_or(0.0);
            let s = self.std.get(j).copied().unwrap_or(1.0).max(1e-6);
            x[j] = ((feats[j] - m) / s).clamp(-6.0, 6.0);
        }

        let mut logits = [0.0f64; NUM_EXPERTS];
        for e in 0..NUM_EXPERTS {
            logits[e] = self.b2.get(e).copied().unwrap_or(0.0);
        }

        if self.hidden_dim > 0
            && self.w1.len() == self.hidden_dim * ROUTER_FEAT_DIM
            && self.b1.len() == self.hidden_dim
            && self.w2.len() == NUM_EXPERTS * self.hidden_dim
        {
            let mut h = vec![0.0f64; self.hidden_dim];
            for i in 0..self.hidden_dim {
                let mut s = self.b1[i];
                let row = i * ROUTER_FEAT_DIM;
                for j in 0..ROUTER_FEAT_DIM {
                    s += self.w1[row + j] * x[j];
                }
                // SiLU activation
                let sig = 1.0 / (1.0 + (-s.clamp(-20.0, 20.0)).exp());
                h[i] = s * sig;
            }
            for e in 0..NUM_EXPERTS {
                let mut s = 0.0;
                let row = e * self.hidden_dim;
                for i in 0..self.hidden_dim {
                    s += self.w2[row + i] * h[i];
                }
                logits[e] += s;
            }
        }

        if self.w_skip.len() == NUM_EXPERTS * ROUTER_FEAT_DIM {
            for e in 0..NUM_EXPERTS {
                let mut s = 0.0;
                let row = e * ROUTER_FEAT_DIM;
                for j in 0..ROUTER_FEAT_DIM {
                    s += self.w_skip[row + j] * x[j];
                }
                logits[e] += s;
            }
        }

        // Mask unavailable specialists (AbstainCash is always available)
        let tau = self.temperature.max(0.1);
        for e in 0..NUM_EXPERTS {
            if !available[e] && e != ExpertId::AbstainCash as usize {
                logits[e] = -1e9;
            } else {
                logits[e] /= tau;
            }
        }

        // Sparse Top-K routing (always retain AbstainCash in the active set so safety cannot be pruned)
        let k = self.top_k.clamp(2, NUM_EXPERTS);
        let mut order: Vec<usize> = (0..NUM_EXPERTS)
            .filter(|&e| available[e] || e == ExpertId::AbstainCash as usize)
            .collect();
        order.sort_by(|&a, &b| {
            logits[b]
                .partial_cmp(&logits[a])
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut keep = [false; NUM_EXPERTS];
        for &e in order.iter().take(k) {
            keep[e] = true;
        }
        keep[ExpertId::AbstainCash as usize] = true;

        let max_l = (0..NUM_EXPERTS)
            .filter(|&e| keep[e])
            .map(|e| logits[e])
            .fold(f64::NEG_INFINITY, f64::max);
        let mut weights = [0.0f64; NUM_EXPERTS];
        let mut sum = 0.0;
        for e in 0..NUM_EXPERTS {
            if keep[e] && logits[e] > -1e8 {
                let v = (logits[e] - max_l).exp();
                weights[e] = v;
                sum += v;
            }
        }
        if sum > 0.0 {
            for w in &mut weights {
                *w /= sum;
            }
        } else {
            weights[ExpertId::AbstainCash as usize] = 1.0;
        }
        weights
    }

    /// Execute unified end-to-end MoE routing across all available specialists for `symbol`.
    pub fn route(
        &self,
        symbol: &str,
        bars: &[Bar],
        ctx: &RouterContext,
        pool: &SpecialistPool<'_>,
    ) -> RoutedDecision {
        let norm_sym = normalize_symbol(symbol);
        let asset_class = classify_asset(&norm_sym);
        let drift = pool
            .drift_report
            .clone()
            .unwrap_or_else(|| crate::portfolio_risk::LiveDriftGuard::default().evaluate());
        let drift_scale = match drift.status {
            DriftStatus::Healthy => 1.0,
            DriftStatus::CautionHalfSize => 0.5,
            DriftStatus::DemotedWait => 0.0,
        };

        let cross = CrossAssetContext {
            peer1_bars: pool.peer1_bars,
            peer2_bars: pool.peer2_bars,
            vix_z_lag1: ctx.vix_z,
            tnx_ret5_lag1: 0.0,
        };

        let mut avail = [false; NUM_EXPERTS];
        let mut pass_flags = [false; NUM_EXPERTS];
        // Passed its own test, whether or not these are the candles it was tested on.
        let mut evidence = [false; NUM_EXPERTS];
        let mut exp_probs = [[1.0 / 3.0; 3]; NUM_EXPERTS];
        let mut exp_vols = [1.0f64; NUM_EXPERTS];
        let mut model_ids = vec![String::new(); NUM_EXPERTS];
        let mut notes = vec![String::new(); NUM_EXPERTS];

        // S0: Native per-market Nexus v6 specialist
        if let Some(mm) = pool.native_model {
            let g = mm.gate();
            if let Some((p, _, out)) = mm.predict_bars_with_cross_context(bars, None, Some(&cross))
            {
                let proven = g.pass && drift_scale > 0.0;
                let effective_pass = proven && mm.fits(bars);
                evidence[0] = proven;
                avail[0] = effective_pass;
                pass_flags[0] = effective_pass;
                exp_probs[0] = p;
                exp_vols[0] = out.pred_vol.max(0.25);
                model_ids[0] = format!("{}:{}", mm.symbol, mm.model_name);
                notes[0] = if effective_pass {
                    g.reason
                } else if drift_scale == 0.0 {
                    drift.reason.clone()
                } else if proven {
                    format!("Tested on {}-minute candles only", mm.decision_tf_min)
                } else {
                    g.reason
                };
            }
        }

        // S1: Verified zero-shot peer specialist
        if let Some(pm) = pool.peer_model {
            let g = pm.gate();
            if g.pass && drift_scale > 0.0 {
                if let Some((p, _, out)) =
                    pm.predict_bars_with_cross_context(bars, None, Some(&cross))
                {
                    evidence[1] = true;
                    avail[1] = pm.fits(bars);
                    pass_flags[1] = avail[1];
                    exp_probs[1] = p;
                    exp_vols[1] = out.pred_vol.max(0.25);
                    model_ids[1] = format!("peer:{}:{}", pm.symbol, pm.model_name);
                    notes[1] = format!("{}'s model, which {}", pm.symbol, g.reason);
                }
            }
        }

        // S2: Macro/Futures daily specialist
        if let Some(fm) = pool.macro_model {
            let g = fm.gate();
            if g.pass && drift_scale > 0.0 {
                if let Some((p, _, out)) =
                    fm.predict_bars_with_cross_context(bars, None, Some(&cross))
                {
                    avail[2] = true;
                    pass_flags[2] = true;
                    exp_probs[2] = p;
                    exp_vols[2] = out.pred_vol.max(0.25);
                    model_ids[2] = format!("macro:{}:{}", fm.symbol, fm.model_name);
                    notes[2] = g.reason;
                }
            }
        }

        // S3: L2 Orderbook HFT specialist
        if let Some(lp) = ctx.l2_probs {
            let tox = ctx.l2_toxicity.unwrap_or(0.0);
            evidence[3] = crate::evidence::judge(ctx.l2_evidence.as_ref()).pass;
            avail[3] = tox < 0.70 && evidence[3];
            pass_flags[3] = avail[3];
            exp_probs[3] = lp;
            exp_vols[3] = 1.0;
            model_ids[3] = "l2_hft_3venue_gdp".into();
            notes[3] = if tox >= 0.70 {
                format!("Toxic L2 flow shield active (tox={tox:.2})")
            } else {
                format!("Live 3-venue L2 microstructure (tox={tox:.2})")
            };
        }

        // S4: Cross-sectional 50-stock alpha ranker specialist
        if let Some(z) = ctx.cross_sectional_z {
            evidence[4] = crate::evidence::judge(ctx.ranker_evidence.as_ref()).pass;
            avail[4] = evidence[4];
            pass_flags[4] = evidence[4];
            let p_up = 1.0 / (1.0 + (-z.clamp(-4.0, 4.0)).exp());
            let p_dn = 1.0 - p_up;
            exp_probs[4] = [p_up * 0.78, p_dn * 0.78, 0.22];
            exp_vols[4] = 1.0;
            model_ids[4] = "chebykan_50stock_ranker".into();
            notes[4] = format!("Rank among stocks z={z:+.2}");
        }

        // S5: Abstain / Cash expert (always available!)
        avail[5] = true;
        pass_flags[5] = true;
        exp_probs[5] = [0.0, 0.0, 1.0];
        exp_vols[5] = 1.0;
        model_ids[5] = "abstain_cash_guard".into();
        notes[5] = "Capital preservation / WAIT expert".into();

        let (router_feats, vol_ratio, regime_label) = extract_router_features(
            &norm_sym,
            bars,
            ctx,
            pass_flags[0],
            drift_scale,
            pass_flags[1],
        );

        let weights = self.route_weights(&router_feats, &avail);
        let abstain_w = weights[ExpertId::AbstainCash as usize];

        // Fuse active directional specialists (normalized over non-abstain weight if trading)
        let mut fused = [0.0f64; 3];
        let mut active_w_sum = 0.0;
        let mut vol_acc = 0.0;
        let mut best_e = ExpertId::AbstainCash as usize;
        let mut best_w = -1.0;
        for e in 0..NUM_EXPERTS {
            if weights[e] > best_w {
                best_w = weights[e];
                best_e = e;
            }
            if e != ExpertId::AbstainCash as usize && weights[e] > 0.0 {
                for c in 0..3 {
                    fused[c] += weights[e] * exp_probs[e][c];
                }
                vol_acc += weights[e] * exp_vols[e];
                active_w_sum += weights[e];
            }
        }
        // Blend in Abstain expert's flat probability mass so high abstain weight suppresses trades cleanly
        fused[2] += abstain_w;
        let p_sum = (fused[0] + fused[1] + fused[2]).max(1e-9);
        for p in &mut fused {
            *p /= p_sum;
        }
        let pred_vol = if active_w_sum > 1e-6 {
            vol_acc / active_w_sum
        } else {
            vol_ratio
        };

        let gp = if self.gate_prob > 0.0 {
            self.gate_prob
        } else {
            0.44
        };
        let gg = if self.gate_gap > 0.0 {
            self.gate_gap
        } else {
            0.06
        };
        let abs_thr = if self.abstain_threshold > 0.0 {
            self.abstain_threshold
        } else {
            0.48
        };

        let has_any_verified = (0..5).any(|e| avail[e] && pass_flags[e]);
        let action = if !has_any_verified
            || abstain_w >= abs_thr
            || drift_scale <= 0.0
            || ctx.l2_toxicity.unwrap_or(0.0) >= 0.70
        {
            "WAIT"
        } else if fused[0] >= gp && (fused[0] - fused[1]) >= gg {
            "BUY"
        } else if fused[1] >= gp && (fused[1] - fused[0]) >= gg {
            "SELL"
        } else {
            "WAIT"
        };

        let confidence = fused[0].max(fused[1]);
        let equity = if ctx.equity > 0.0 { ctx.equity } else { 1000.0 };
        let lot_step = if ctx.lot_step > 0.0 {
            ctx.lot_step
        } else {
            0.01
        };
        let est_lots = if equity < 100.0 { 0.01 } else { 0.04 };
        let recommended_exit_mode = select_hybrid_exit_mode(equity, est_lots, lot_step, &norm_sym);

        let specialists: Vec<RoutedSpecialistVote> = ExpertId::ALL
            .iter()
            .enumerate()
            .filter(|&(i, _)| avail[i] || !model_ids[i].is_empty() || i == 5)
            .map(|(i, &eid)| RoutedSpecialistVote {
                expert: eid,
                expert_name: eid.name().to_string(),
                model_id: if model_ids[i].is_empty() {
                    "unloaded".into()
                } else {
                    model_ids[i].clone()
                },
                gate_weight: (weights[i] * 1000.0).round() / 1000.0,
                available: avail[i],
                evidence_pass: pass_flags[i] || evidence[i],
                probs: [
                    (exp_probs[i][0] * 10000.0).round() / 10000.0,
                    (exp_probs[i][1] * 10000.0).round() / 10000.0,
                    (exp_probs[i][2] * 10000.0).round() / 10000.0,
                ],
                pred_vol: (exp_vols[i] * 1000.0).round() / 1000.0,
                note: notes[i].clone(),
            })
            .collect();

        let primary_expert = ExpertId::ALL[best_e].name().to_string();
        let rationale = if action == "WAIT" {
            if !has_any_verified {
                format!(
                    "Nexus-MoE Router routed {norm_sym} ({regime_label}) to abstain_cash ({:.0}%): no tested model covers this market or timeframe.",
                    abstain_w * 100.0
                )
            } else {
                format!(
                    "Nexus-MoE Router held WAIT on {norm_sym} ({regime_label}): primary={primary_expert} ({:.0}%), abstain={:.0}%, p=[{:.2}/{:.2}/{:.2}].",
                    best_w * 100.0,
                    abstain_w * 100.0,
                    fused[0],
                    fused[1],
                    fused[2]
                )
            }
        } else {
            format!(
                "Nexus-MoE Router routed {norm_sym} ({regime_label}) -> {action} via {primary_expert} ({:.0}% weight, vol {pred_vol:.2}x, p=[{:.2}/{:.2}/{:.2}]).",
                best_w * 100.0,
                fused[0],
                fused[1],
                fused[2]
            )
        };

        RoutedDecision {
            symbol: norm_sym,
            asset_class,
            action: action.to_string(),
            probs: [
                (fused[0] * 10000.0).round() / 10000.0,
                (fused[1] * 10000.0).round() / 10000.0,
                (fused[2] * 10000.0).round() / 10000.0,
            ],
            confidence: (confidence * 10000.0).round() / 10000.0,
            abstain_weight: (abstain_w * 1000.0).round() / 1000.0,
            primary_expert,
            pred_vol: (pred_vol * 1000.0).round() / 1000.0,
            regime_label,
            recommended_exit_mode,
            risk_multiplier: drift_scale * (1.0 - abstain_w).clamp(0.25, 1.0),
            router_version: self.version.clone(),
            specialists,
            rationale,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_bars(n: usize, start: f64, step: f64) -> Vec<Bar> {
        (0..n)
            .map(|i| {
                let c = start + i as f64 * step;
                Bar {
                    time: 1_700_000_000 + i as i64 * 3600,
                    open: c - 0.3 * step.abs().max(1.0),
                    high: c + 1.2 * step.abs().max(1.0),
                    low: c - 1.2 * step.abs().max(1.0),
                    close: c,
                    volume: 1000.0 + (i % 5) as f64 * 100.0,
                }
            })
            .collect()
    }

    #[test]
    fn router_abstains_cleanly_on_toxic_l2_or_no_verified_specialist() {
        let router = NexusRouterWeights::default();
        let bars = synth_bars(60, 60000.0, 40.0);

        // No specialists loaded -> must WAIT with 100% abstain weight
        let dec = router.route(
            "BTCUSD",
            &bars,
            &RouterContext::default(),
            &SpecialistPool::default(),
        );
        assert_eq!(dec.action, "WAIT");
        assert!((dec.abstain_weight - 1.0).abs() < 1e-6);

        // Toxic L2 book -> must WAIT even when L2 probabilities are directional
        let toxic_ctx = RouterContext {
            l2_toxicity: Some(0.88),
            l2_probs: Some([0.80, 0.10, 0.10]),
            ..Default::default()
        };
        let dec_tox = router.route("BTCUSD", &bars, &toxic_ctx, &SpecialistPool::default());
        assert_eq!(dec_tox.action, "WAIT");
        assert_eq!(dec_tox.regime_label, "toxic_l2_flow");
    }

    #[test]
    fn a_markets_own_model_votes_only_on_the_candles_it_was_tested_on() {
        let raw = std::fs::read_to_string(
            crate::market_models::resolve_models_dir().join("markets/BTCUSD.json"),
        )
        .unwrap();
        let mut model: PerMarketModel = serde_json::from_str(&raw).unwrap();
        assert!(model.gate().pass, "bundled research model is active");
        model.evidence = Some(crate::evidence::Evidence::default());
        assert!(!model.gate().pass, "explicit failing evidence blocks model");
        model.evidence = Some(crate::evidence::passing());
        let pool = SpecialistPool {
            native_model: Some(&model),
            ..Default::default()
        };
        let hourly = synth_bars(120, 60000.0, 40.0);
        let mut quarter = hourly.clone();
        for (i, b) in quarter.iter_mut().enumerate() {
            b.time = 1_700_000_000 + i as i64 * 900;
        }
        let vote = |bars: &[Bar]| {
            let r = NexusRouterWeights::default().route(
                "BTCUSD",
                bars,
                &RouterContext::default(),
                &pool,
            );
            (r.specialists[0].available, r.action)
        };
        assert!(vote(&hourly).0);
        let r = NexusRouterWeights::default().route(
            "BTCUSD",
            &quarter,
            &RouterContext::default(),
            &pool,
        );
        assert!(r.specialists[0].evidence_pass);
        assert_eq!(vote(&quarter), (false, "WAIT".to_string()));
    }

    #[test]
    fn a_stock_ranking_rejects_failing_evidence_and_runs_with_passing_evidence() {
        let router = NexusRouterWeights::default();
        let bars = synth_bars(60, 210.0, 0.8);
        let ctx = RouterContext {
            cross_sectional_z: Some(2.4),
            equity: 1000.0,
            ranker_evidence: Some(crate::evidence::Evidence::default()),
            ..Default::default()
        };
        assert_eq!(
            router
                .route("NVDA", &bars, &ctx, &SpecialistPool::default())
                .action,
            "WAIT"
        );
        let ctx = RouterContext {
            ranker_evidence: Some(crate::evidence::passing()),
            ..ctx
        };
        let dec = router.route("NVDA", &bars, &ctx, &SpecialistPool::default());
        assert_eq!(dec.asset_class, AssetClass::Equity);
        assert_eq!(dec.action, "BUY");
        assert_eq!(dec.primary_expert, "cross_sectional_equity");
    }
}
