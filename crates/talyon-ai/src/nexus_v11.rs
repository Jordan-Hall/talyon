//! Pure-Rust inference engine for **Talyon Nexus v11 EdgePro (Wave 9 XL)** (`NexusV11EdgeProModel`).
//!
//! Distilled from the **16.93M-parameter `NexusV11MacroMoETransformer`** (Dual-Scale Causal Patch
//! Tokenizer + 4-Layer RoPE Causal Transformer + Sparse SwiGLU Mixture-of-Experts + 45-Market Daily
//! Macro + Distributional QR-DQN 5-Quantile Critic + MFE/MAE + 4-Depth Recency-Weighted LightGBM)
//! into a **703K-parameter pure-Rust SwiGLU-Dory K=6 EdgePro Student** running in `< 90 µs/bar`
//! with ZERO external dependencies (`serde` + `serde_json` only, native Desktop/Server/Mobile/WASM):
//!
//! - **72-Feature Strictly Causal Extractor (`extract_wave9_72f`)**:
//!   - `0..58`: Wave 8 MTF (`M15 + H1 + H4 + D1`) + Cross-Asset Rough-Path Depth-2 Lévy Area + FracDiff `d=0.40`.
//!   - `58..66`: Optional strictly causal Global Macro Regime (`VIX_z`, `VIX_r5`, `DXY_r5`, `TNX_r10`,
//!     `HYG-TLT_r10`, `SPX_r10`, `GOLD-OIL_r10`, `macro_disp`, strictly `ts_d1 <= ts_h1 - 86_400`;
//!     gracefully `0.0` when omitted; trained with 25% modality dropout).
//!   - `66..72`: Unsigned Asset-Class & Causal Spread-Liquidity Context (`fx_major`, `jpy_cross`,
//!     `crypto`, `index`, `metal_oil`, `log(causal_spr2x_r / 0.08)`).
//! - **Distributional Risk-Adjusted Entry Scoring**:
//!   Predicts `[logits_3, Q_2x_2, CVaR_25_2, MFE_2]` with exact BUY↔SELL sign-equivariance (`sym_err = 0.0`)
//!   and computes `U = Q_2x - cvar_pen * max(0, -CVaR_25 - 0.55) + mfe_w * (MFE - 1.2)`.
//! - **Purged Empirical Bayes Per-Market Hurdles + Spread-Spike/Session Gating + `DoryExitCritic v3`
//!   + `LearnerMemoryGraph` Dual-Loop (`exit_ts <= now_ts`, veto-only)**.

use crate::OhlcvBar;
use crate::learner_memory::{FINGERPRINT_DIM, LearnerMemoryGraph, MemoryContext};
use crate::nexus_exit::NexusExitPolicy;
use crate::nexus_v10::{NEXUS_V10_FEATURES, NEXUS_V10_SIGN_MASK, extract_wave8_58f};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

/// Exact feature dimension of Wave 9 XL / Nexus v11 EdgePro.
pub const NEXUS_V11_FEATURES: usize = 72;

const CRYPTO_SYMS: &[&str] = &["BTCUSD", "ETHUSD", "SOLUSD", "XRPUSD", "BTCUSDT", "ETHUSDT", "SOLUSDT", "XRPUSDT"];
const FX_MAJOR_SYMS: &[&str] = &["EURUSD", "GBPUSD", "AUDUSD", "NZDUSD", "USDCHF", "USDCAD", "USDJPY", "EURGBP"];
const JPY_CROSS_SYMS: &[&str] = &["USDJPY", "EURJPY", "GBPJPY", "AUDJPY"];
const INDEX_SYMS: &[&str] = &["SPX500", "NAS100", "GER40", "US30", "UK100"];
const METAL_OIL_SYMS: &[&str] = &["XAUUSD", "XAGUSD", "USOIL"];

/// Exact BUY <-> SELL sign-equivariance mask matching `SIGN_MASK_72` in
/// `tools/kaggle/talyon_wave9_nexus_v11_xl.py`.
pub fn nexus_v11_sign_mask() -> [f32; NEXUS_V11_FEATURES] {
    let mut m = [1.0f32; NEXUS_V11_FEATURES];
    m[..NEXUS_V10_FEATURES].copy_from_slice(&NEXUS_V10_SIGN_MASK);
    // 58..66 Global Macro Regime + 66..72 Asset-Class Context are unsigned (+1.0 invariant)
    m
}

/// Exact BUY <-> SELL sign-equivariance mask for Wave 12/13 (`SIGN_MASK_72` with 4 TickMicro
/// features at `66..70` and 2 Context features at `70..72`).
pub fn nexus_v12_sign_mask() -> [f32; NEXUS_V11_FEATURES] {
    let mut m = [1.0f32; NEXUS_V11_FEATURES];
    m[..NEXUS_V10_FEATURES].copy_from_slice(&NEXUS_V10_SIGN_MASK);
    // 58..66 Global Macro Regime (+1), 66..68 p95_spread & tick_rv (+1),
    // 68..70 vwap_dev & hl_order_ema4 (-1), 70..72 is_crypto & log_causal_spr (+1)
    m[68] = -1.0;
    m[69] = -1.0;
    m
}

/// Optional strictly causal tick-bar microstructure snapshot (`66..70` in Wave 12/13 EdgeXL).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct TickMicroSnapshot {
    pub p95_spread_log_ratio: f64,
    pub tick_rv_log_ratio: f64,
    pub vwap_dev: f64,
    pub hl_order_ema4: f64,
}

impl TickMicroSnapshot {
    pub fn to_array(&self) -> [f32; 4] {
        [
            self.p95_spread_log_ratio.clamp(0.0, 3.0) as f32,
            self.tick_rv_log_ratio.clamp(-3.0, 3.0) as f32,
            self.vwap_dev.clamp(-3.0, 3.0) as f32,
            self.hl_order_ema4.clamp(-1.0, 1.0) as f32,
        ]
    }
}

/// Optional strictly causal global macro snapshot (`ts_d1 <= bar_ts - 86_400`) matching features `58..66`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct GlobalMacroSnapshot {
    pub vix_z: f64,
    pub vix_r5: f64,
    pub dxy_r5: f64,
    pub tnx_r10: f64,
    pub hyg_tlt_r10: f64,
    pub spx_r10: f64,
    pub gold_oil_r10: f64,
    pub macro_disp: f64,
}

impl GlobalMacroSnapshot {
    pub fn to_array(&self) -> [f32; 8] {
        [
            self.vix_z.clamp(-4.0, 4.0) as f32,
            self.vix_r5.clamp(-4.0, 4.0) as f32,
            self.dxy_r5.clamp(-4.0, 4.0) as f32,
            self.tnx_r10.clamp(-4.0, 4.0) as f32,
            self.hyg_tlt_r10.clamp(-4.0, 4.0) as f32,
            self.spx_r10.clamp(-4.0, 4.0) as f32,
            self.gold_oil_r10.clamp(-4.0, 4.0) as f32,
            self.macro_disp.clamp(-3.0, 4.0) as f32,
        ]
    }
}

/// Strictly causal sliding-window quantile rank gate matching `CausalRollingRankGate` in
/// Wave 9B/9C (`push_and_quantile` ranks `val` strictly against PRIOR observations only).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CausalRollingRankGate {
    pub window: usize,
    pub min_warmup: usize,
    buf: VecDeque<f64>,
}

impl CausalRollingRankGate {
    pub fn new(window: usize) -> Self {
        Self {
            window: window.max(16),
            min_warmup: 80,
            buf: VecDeque::with_capacity(window.max(16) + 1),
        }
    }

    /// Computes the strictly causal quantile of `val` against prior observations, then appends `val`.
    pub fn push_and_quantile(&mut self, val: f64) -> f64 {
        let n = self.buf.len();
        let q = if n < self.min_warmup {
            0.5
        } else {
            let le = self.buf.iter().filter(|&&x| x <= val).count();
            (le as f64) / (n as f64)
        };
        if self.buf.len() >= self.window {
            self.buf.pop_front();
        }
        self.buf.push_back(val);
        q
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }
}

/// Maps a trading symbol to its correlated risk cluster for portfolio heat-cap gating
/// (`max_cluster = 2`, `max_total = 5` in Wave 9B/9C).
pub fn cluster_of_symbol(symbol: &str) -> &'static str {
    let norm = symbol.trim().to_ascii_uppercase();
    let s = norm.as_str();
    if CRYPTO_SYMS.contains(&s) {
        "CRYPTO"
    } else if JPY_CROSS_SYMS.contains(&s) {
        "JPY"
    } else if FX_MAJOR_SYMS.contains(&s) {
        "FX_USD"
    } else if INDEX_SYMS.contains(&s) {
        "INDICES"
    } else if METAL_OIL_SYMS.contains(&s) {
        "METALS"
    } else {
        "OTHER"
    }
}

/// Operating-point calibration parameters for a Wave 9 XL tier (`hft_active`, `active_swing`, `selective_alpha`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wave9OperatingPoint {
    pub edge_thr: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rolling_rank_thr: Option<f64>,
    pub max_2x_spr_r: f64,
    #[serde(default)]
    pub cvar_pen: f64,
    #[serde(default)]
    pub mfe_w: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_spread_spike: Option<f64>,
    #[serde(default)]
    pub market_eb_hurdles: HashMap<String, f64>,
}

impl Default for Wave9OperatingPoint {
    fn default() -> Self {
        Self {
            edge_thr: 0.04,
            rolling_rank_thr: None,
            max_2x_spr_r: 0.18,
            cvar_pen: 0.08,
            mfe_w: 0.03,
            max_spread_spike: Some(2.25),
            market_eb_hurdles: HashMap::new(),
        }
    }
}

/// Serializable weights + calibrated gates + embedded `DoryExitCritic v3` policy for Nexus v11 EdgePro.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexusV11EdgeProModel {
    pub version: String,
    pub model_name: String,
    pub feat_dim: usize,
    pub n_freq: usize,
    pub d_model: usize,
    pub n_loops: usize,
    #[serde(default)]
    pub student_params: usize,
    #[serde(default)]
    pub teacher_params: usize,
    #[serde(default = "default_sl_mult")]
    pub sl_atr_mult: f64,
    #[serde(default = "default_tp_mult")]
    pub tp_atr_mult: f64,
    #[serde(default = "default_horizon")]
    pub horizon_bars: usize,
    #[serde(default = "default_skip_hours")]
    pub skip_roll_hours_utc: Vec<u8>,
    #[serde(default)]
    pub operating_points: HashMap<String, Wave9OperatingPoint>,

    pub sign_mask: Vec<f32>,
    pub plr_freq: Vec<f32>,
    pub plr_proj_weight: Vec<f32>,
    pub plr_proj_bias: Vec<f32>,
    pub loop_norm_w: Vec<f32>,
    pub loop_fc1_a_weight: Vec<f32>,
    pub loop_fc1_a_bias: Vec<f32>,
    pub loop_fc1_b_weight: Vec<f32>,
    pub loop_fc1_b_bias: Vec<f32>,
    pub loop_fc2_weight: Vec<f32>,
    pub loop_fc2_bias: Vec<f32>,
    pub loop_gate_weight: Vec<f32>,
    pub loop_gate_bias: Vec<f32>,
    pub head_cls_weight: Vec<f32>,
    pub head_cls_bias: Vec<f32>,
    pub head_q_weight: Vec<f32>,
    pub head_q_bias: Vec<f32>,
    pub head_cvar_weight: Vec<f32>,
    pub head_cvar_bias: Vec<f32>,
    pub head_mfe_weight: Vec<f32>,
    pub head_mfe_bias: Vec<f32>,
    pub skip_cls_weight: Vec<f32>,
    pub skip_cls_bias: Vec<f32>,
    pub skip_q_weight: Vec<f32>,
    pub skip_q_bias: Vec<f32>,

    #[serde(default)]
    pub exit_policy: NexusExitPolicy,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oos_summary: Option<serde_json::Value>,

    #[serde(default)]
    pub parity_sample_x: Vec<Vec<f32>>,
    #[serde(default)]
    pub parity_sample_logits: Vec<Vec<f32>>,
    #[serde(default)]
    pub parity_sample_q: Vec<Vec<f32>>,
    #[serde(default)]
    pub parity_sample_cvar: Vec<Vec<f32>>,
    #[serde(default)]
    pub parity_sample_mfe: Vec<Vec<f32>>,
    #[serde(default)]
    pub exit_parity_sample_x: Vec<Vec<f64>>,
    #[serde(default)]
    pub exit_parity_sample_y: Vec<f64>,
}

fn default_sl_mult() -> f64 {
    1.60
}
fn default_tp_mult() -> f64 {
    3.20
}
fn default_horizon() -> usize {
    36
}
fn default_skip_hours() -> Vec<u8> {
    vec![21, 22, 23, 0]
}

/// Raw distributional outputs of `NexusV11EdgeProModel::predict_raw`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NexusV11RawOutput {
    pub logits: [f32; 3],
    pub q_2x: [f32; 2],
    pub cvar_25: [f32; 2],
    pub mfe: [f32; 2],
}

/// Structured Wave 9 XL Dual-Loop trade decision returned by [`NexusV11EdgeProModel::decide_with_memory`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexusV11Decision {
    pub symbol: String,
    pub tier: String,
    pub version: String,
    pub model_name: String,
    /// `"BUY" | "SELL" | "WAIT"`
    pub action: String,
    /// `[p_buy, p_sell, p_wait]`
    pub probs: [f64; 3],
    /// Raw expected post-2x-spread R `[Q_buy_2x, Q_sell_2x]`.
    pub expected_r_2x: [f64; 2],
    /// Risk-adjusted utility `[U_buy, U_sell]` after CVaR/MFE and Learner-1 veto adjustment.
    pub utility_2x: [f64; 2],
    /// Predicted left-tail `CVaR_25` `[cvar_buy, cvar_sell]`.
    pub cvar_25: [f64; 2],
    /// Predicted 36h Max Favorable Excursion `[mfe_buy, mfe_sell]`.
    pub mfe: [f64; 2],
    pub gated_reason: Option<String>,
    pub atr14: f64,
    pub spread_2x_r: f64,
    pub memory_applied: bool,
    pub features: Vec<f32>,
}

#[inline]
fn silu_f32(x: f32) -> f32 {
    x / (1.0 + (-x).exp())
}

#[inline]
fn sigmoid_f32(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

#[inline]
fn softplus_f32(x: f32) -> f32 {
    if x > 20.0 {
        x
    } else if x < -20.0 {
        x.exp()
    } else {
        (1.0 + x.exp()).ln()
    }
}

#[inline]
fn dot_f32(a: &[f32], b: &[f32]) -> f32 {
    let mut s = 0.0f32;
    for (x, y) in a.iter().zip(b.iter()) {
        s += x * y;
    }
    s
}

#[inline]
fn rms_norm_f32(x: &[f32], w: &[f32], out: &mut [f32]) {
    let d = x.len();
    let mut ms = 0.0f32;
    for &v in x {
        ms += v * v;
    }
    let inv = 1.0 / ((ms / (d as f32)) + 1e-6).sqrt();
    for i in 0..d {
        out[i] = x[i] * inv * w[i];
    }
}

fn dory_learner_veto_adjust_v11(qb: f64, qs: f64, mem: &MemoryContext) -> (f64, f64) {
    let trust = mem.regime_trust.clamp(0.0, 1.0);
    if trust <= 1e-4 && !mem.regime_shift_detected {
        return (qb, qs);
    }
    let pen_l = 0.25 * trust * mem.buy_bias_r.min(0.0);
    let pen_s = 0.25 * trust * mem.sell_bias_r.min(0.0);
    let slp_pen = 0.35 * trust * (mem.expected_slippage_r - 0.14).max(0.0);
    let sh_pen = if mem.regime_shift_detected { 0.08 } else { 0.0 };
    (qb + pen_l - slp_pen - sh_pen, qs + pen_s - slp_pen - sh_pen)
}

/// Computes strictly causal 8-feature HTF summary matching `_causal_htf_8` in Wave 8c/12/13
/// (`[r1, r3, r6, ema20_d, pos20, log_atr_s_l, clv, ema20_50]`) from an explicit higher-timeframe
/// bar slice (e.g. deep historical H4 or D1 back-data provided by the live harness), strictly
/// filtering to completed bars before the current `h1_ts` bucket.
fn extract_explicit_htf_8f<B: OhlcvBar>(
    bars: &[B],
    h1_ts: i64,
    cur_h: f64,
    cur_l: f64,
    cur_c: f64,
    bucket_sec: i64,
) -> Option<[f32; 8]> {
    let cur_bucket = h1_ts.div_euclid(bucket_sec);
    let closed: Vec<&B> = bars
        .iter()
        .filter(|b| b.bar_time().div_euclid(bucket_sec) < cur_bucket)
        .collect();
    let m = closed.len();
    if m < 2 {
        return None;
    }
    let mut htf_c = Vec::with_capacity(m);
    let mut htf_h = Vec::with_capacity(m);
    let mut htf_l = Vec::with_capacity(m);
    let mut htf_tr = Vec::with_capacity(m);
    let mut prev_c = closed[0].bar_close();
    let mut ema20 = prev_c;
    let mut ema50 = prev_c;
    let a20 = 2.0 / 21.0;
    let a50 = 2.0 / 51.0;
    for b in &closed {
        let bh = b.bar_high();
        let bl = b.bar_low();
        let bc = b.bar_close();
        htf_c.push(bc);
        htf_h.push(bh);
        htf_l.push(bl);
        htf_tr.push((bh - bl).max((bh - prev_c).abs()).max((bl - prev_c).abs()));
        ema20 = a20 * bc + (1.0 - a20) * ema20;
        ema50 = a50 * bc + (1.0 - a50) * ema50;
        prev_c = bc;
    }
    let mean_tail = |xs: &[f64], w: usize| -> f64 {
        let s = xs.len().saturating_sub(w);
        let slice = &xs[s..];
        slice.iter().sum::<f64>() / (slice.len().max(1) as f64)
    };
    let atr_s = mean_tail(&htf_tr, 14).max(1e-9);
    let atr_l = if m >= 5 { mean_tail(&htf_tr, 40) } else { atr_s }.max(1e-9);
    let c1 = htf_c[m - 1];
    let c3 = if m >= 3 { htf_c[m - 3] } else { htf_c[0] };
    let c6 = if m >= 6 { htf_c[m - 6] } else { htf_c[0] };
    let lo_i = m.saturating_sub(20);
    let mut win_h = cur_h;
    let mut win_l = cur_l;
    for i in lo_i..m {
        if htf_h[i] > win_h { win_h = htf_h[i]; }
        if htf_l[i] < win_l { win_l = htf_l[i]; }
    }
    Some([
        ((cur_c - c1) / atr_s).clamp(-5.0, 5.0) as f32,
        ((cur_c - c3) / (atr_s * 3.0f64.sqrt())).clamp(-5.0, 5.0) as f32,
        ((cur_c - c6) / (atr_s * 6.0f64.sqrt())).clamp(-5.0, 5.0) as f32,
        ((cur_c - ema20) / (atr_s * 2.5)).clamp(-5.0, 5.0) as f32,
        (2.0 * (cur_c - win_l) / (win_h - win_l).max(1e-9) - 1.0).clamp(-1.0, 1.0) as f32,
        (atr_s / atr_l).ln().clamp(-2.5, 2.5) as f32,
        ((2.0 * cur_c - cur_h - cur_l) / (cur_h - cur_l).max(1e-9)).clamp(-1.0, 1.0) as f32,
        ((ema20 - ema50) / (atr_s * 3.0)).clamp(-5.0, 5.0) as f32,
    ])
}

/// Strictly causal 72-feature extractor for **Nexus v11 EdgePro / EdgeXL (Wave 9–13)** with optional
/// explicit multi-timeframe back-data (`m15_bars`, `h4_bars`, `d1_bars` — e.g. 250+ daily bars!).
/// When `h4_bars` / `d1_bars` are omitted, seamlessly falls back to resampling from `bars_h1`.
/// Returns `(features_72, atr14)`.
#[allow(clippy::too_many_arguments)]
pub fn extract_wave9_72f_mtf<B: OhlcvBar>(
    symbol: &str,
    bars_h1: &[B],
    m15_bars: Option<&[B]>,
    h4_bars: Option<&[B]>,
    d1_bars: Option<&[B]>,
    peer1: Option<(&[B], f64)>,
    peer2: Option<(&[B], f64)>,
    macro_snap: Option<&GlobalMacroSnapshot>,
    real_spread: Option<f64>,
    causal_spr2x_r_ema: Option<f64>,
    sl_atr_mult: f64,
) -> Option<([f32; NEXUS_V11_FEATURES], f64)> {
    let (f58, atr14) = extract_wave8_58f(bars_h1, m15_bars, peer1, peer2, real_spread)?;
    let mut out = [0.0f32; NEXUS_V11_FEATURES];
    out[..NEXUS_V10_FEATURES].copy_from_slice(&f58);

    // Override H4 (20..28) and D1 (28..36) with exact Wave 8c/12/13 8-feature HTF summary when explicit back-data is provided!
    let last_bar = bars_h1.last()?;
    let last_ts = last_bar.bar_time();
    let cur_h = last_bar.bar_high();
    let cur_l = last_bar.bar_low();
    let cur_c = last_bar.bar_close();
    let mut htf_updated = false;
    if let Some(hb) = h4_bars {
        if let Some(h4f) = extract_explicit_htf_8f(hb, last_ts, cur_h, cur_l, cur_c, 14_400) {
            out[20..28].copy_from_slice(&h4f);
            htf_updated = true;
        }
    }
    if let Some(db) = d1_bars {
        if let Some(d1f) = extract_explicit_htf_8f(db, last_ts, cur_h, cur_l, cur_c, 86_400) {
            out[28..36].copy_from_slice(&d1f);
            htf_updated = true;
        }
    }
    if htf_updated {
        // Recompute cross-TF features 38..42 using updated H4 (20..28) & D1 (28..36)
        let sgn = |v: f32| if v > 0.0 { 1.0 } else if v < 0.0 { -1.0 } else { 0.0 };
        out[38] = (0.5 * (out[23] + out[31]) * (-out[0] - 0.5 * out[1])).clamp(-6.0, 6.0);
        out[39] = (sgn(out[23]) * sgn(out[5]) * out[7].abs()).clamp(-1.0, 1.0);
        out[40] = (out[13] - out[33]).clamp(-3.0, 3.0);
        out[41] = (out[16] / (out[1].abs() + out[20].abs() + 0.25).max(0.25)).clamp(0.0, 4.0);
    }

    // 58..66: Strictly causal global macro regime (gracefully 0.0 when omitted)
    if let Some(m) = macro_snap {
        out[58..66].copy_from_slice(&m.to_array());
    }

    // 66..72: Unsigned asset-class & causal spread-liquidity rank
    let norm = symbol.trim().to_ascii_uppercase();
    let risk = (sl_atr_mult.max(0.1) * atr14).max(1e-9);
    let spr2x_r = causal_spr2x_r_ema
        .filter(|v| v.is_finite() && *v > 0.0)
        .or_else(|| real_spread.filter(|s| s.is_finite() && *s >= 0.0).map(|s| 2.0 * s / risk))
        .unwrap_or(0.08);
    out[66] = if FX_MAJOR_SYMS.contains(&norm.as_str()) { 1.0 } else { 0.0 };
    out[67] = if JPY_CROSS_SYMS.contains(&norm.as_str()) { 1.0 } else { 0.0 };
    out[68] = if CRYPTO_SYMS.contains(&norm.as_str()) { 1.0 } else { 0.0 };
    out[69] = if INDEX_SYMS.contains(&norm.as_str()) { 1.0 } else { 0.0 };
    out[70] = if METAL_OIL_SYMS.contains(&norm.as_str()) { 1.0 } else { 0.0 };
    out[71] = (spr2x_r.max(0.01) / 0.08).ln().clamp(-2.5, 2.5) as f32;

    Some((out, atr14))
}

/// Strictly causal 72-feature extractor for **Nexus v11 EdgePro (Wave 9 XL)**.
/// Returns `(features_72, atr14)`.
#[allow(clippy::too_many_arguments)]
pub fn extract_wave9_72f<B: OhlcvBar>(
    symbol: &str,
    bars_h1: &[B],
    m15_bars: Option<&[B]>,
    peer1: Option<(&[B], f64)>,
    peer2: Option<(&[B], f64)>,
    macro_snap: Option<&GlobalMacroSnapshot>,
    real_spread: Option<f64>,
    causal_spr2x_r_ema: Option<f64>,
    sl_atr_mult: f64,
) -> Option<([f32; NEXUS_V11_FEATURES], f64)> {
    extract_wave9_72f_mtf(
        symbol, bars_h1, m15_bars, None, None, peer1, peer2, macro_snap, real_spread, causal_spr2x_r_ema, sl_atr_mult,
    )
}

impl NexusV11EdgeProModel {
    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        let model: Self = serde_json::from_str(raw)
            .map_err(|e| format!("failed to parse NexusV11EdgeProModel JSON: {e}"))?;
        if !model.is_valid() {
            return Err("invalid NexusV11EdgeProModel weight dimensions".into());
        }
        Ok(model)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_installed() -> Option<Self> {
        for dir in crate::candidate_models_dirs() {
            let p = dir.join("nexus_v11_edge_pro.json");
            if let Ok(raw) = std::fs::read_to_string(&p) {
                if let Ok(m) = Self::from_json_str(&raw) {
                    return Some(m);
                }
            }
        }
        None
    }

    pub fn is_valid(&self) -> bool {
        let f = self.feat_dim;
        let nf = self.n_freq;
        let d = self.d_model;
        if f != NEXUS_V11_FEATURES || nf == 0 || d == 0 || d > 512 || self.n_loops == 0 {
            return false;
        }
        let plr_in = f * (2 * nf + 1);
        self.sign_mask.len() == f
            && self.plr_freq.len() == f * nf
            && self.plr_proj_weight.len() == d * plr_in
            && self.plr_proj_bias.len() == d
            && self.loop_norm_w.len() == d
            && self.loop_fc1_a_weight.len() == d * (2 * d)
            && self.loop_fc1_a_bias.len() == d
            && self.loop_fc1_b_weight.len() == d * (2 * d)
            && self.loop_fc1_b_bias.len() == d
            && self.loop_fc2_weight.len() == d * d
            && self.loop_fc2_bias.len() == d
            && self.loop_gate_weight.len() == d * (2 * d)
            && self.loop_gate_bias.len() == d
            && self.head_cls_weight.len() == 3 * d
            && self.head_cls_bias.len() == 3
            && self.head_q_weight.len() == 2 * d
            && self.head_q_bias.len() == 2
            && self.head_cvar_weight.len() == 2 * d
            && self.head_cvar_bias.len() == 2
            && self.head_mfe_weight.len() == 2 * d
            && self.head_mfe_bias.len() == 2
            && self.skip_cls_weight.len() == 3 * f
            && self.skip_cls_bias.len() == 3
            && self.skip_q_weight.len() == 2 * f
            && self.skip_q_bias.len() == 2
    }

    fn forward_one(&self, x: &[f32; NEXUS_V11_FEATURES]) -> NexusV11RawOutput {
        let f = self.feat_dim;
        let nf = self.n_freq;
        let d = self.d_model;
        let plr_in = f * (2 * nf + 1);
        let tau = std::f32::consts::TAU;

        let mut pf = vec![0.0f32; plr_in];
        pf[..f].copy_from_slice(x);
        let sin_off = f;
        let cos_off = f + f * nf;
        for i in 0..f {
            let xi = x[i];
            for k in 0..nf {
                let ang = tau * xi * self.plr_freq[i * nf + k];
                let (s, c) = ang.sin_cos();
                pf[sin_off + i * nf + k] = s;
                pf[cos_off + i * nf + k] = c;
            }
        }

        let mut h0 = vec![0.0f32; d];
        for r in 0..d {
            let row = &self.plr_proj_weight[r * plr_in..(r + 1) * plr_in];
            h0[r] = silu_f32(dot_f32(row, &pf) + self.plr_proj_bias[r]);
        }

        let mut h = h0.clone();
        let mut hn = vec![0.0f32; d];
        let mut inp = vec![0.0f32; 2 * d];
        let mut swi = vec![0.0f32; d];
        let mut upd = vec![0.0f32; d];
        let mut gate = vec![0.0f32; d];

        for _ in 0..self.n_loops {
            rms_norm_f32(&h, &self.loop_norm_w, &mut hn);
            inp[..d].copy_from_slice(&hn);
            inp[d..2 * d].copy_from_slice(&h0);
            for r in 0..d {
                let row_a = &self.loop_fc1_a_weight[r * 2 * d..(r + 1) * 2 * d];
                let row_b = &self.loop_fc1_b_weight[r * 2 * d..(r + 1) * 2 * d];
                let row_g = &self.loop_gate_weight[r * 2 * d..(r + 1) * 2 * d];
                let a = dot_f32(row_a, &inp) + self.loop_fc1_a_bias[r];
                let b = dot_f32(row_b, &inp) + self.loop_fc1_b_bias[r];
                swi[r] = silu_f32(a) * b;
                gate[r] = sigmoid_f32(dot_f32(row_g, &inp) + self.loop_gate_bias[r]);
            }
            for r in 0..d {
                let row2 = &self.loop_fc2_weight[r * d..(r + 1) * d];
                upd[r] = dot_f32(row2, &swi) + self.loop_fc2_bias[r];
            }
            for r in 0..d {
                h[r] += gate[r] * upd[r];
            }
        }

        let mut hf = vec![0.0f32; d];
        rms_norm_f32(&h, &self.loop_norm_w, &mut hf);

        let mut logits = [0.0f32; 3];
        for r in 0..3 {
            let hc = &self.head_cls_weight[r * d..(r + 1) * d];
            let sc = &self.skip_cls_weight[r * f..(r + 1) * f];
            logits[r] = dot_f32(hc, &hf) + self.head_cls_bias[r] + dot_f32(sc, x) + self.skip_cls_bias[r];
        }
        let mut q_2x = [0.0f32; 2];
        let mut cvar_25 = [0.0f32; 2];
        let mut mfe = [0.0f32; 2];
        for r in 0..2 {
            let hq = &self.head_q_weight[r * d..(r + 1) * d];
            let sq = &self.skip_q_weight[r * f..(r + 1) * f];
            q_2x[r] = dot_f32(hq, &hf) + self.head_q_bias[r] + dot_f32(sq, x) + self.skip_q_bias[r];

            let hcv = &self.head_cvar_weight[r * d..(r + 1) * d];
            cvar_25[r] = dot_f32(hcv, &hf) + self.head_cvar_bias[r];

            let hmf = &self.head_mfe_weight[r * d..(r + 1) * d];
            mfe[r] = softplus_f32(dot_f32(hmf, &hf) + self.head_mfe_bias[r]);
        }

        NexusV11RawOutput { logits, q_2x, cvar_25, mfe }
    }

    /// Exact BUY <-> SELL sign-equivariant forward pass matching PyTorch bit-for-bit (`< 1e-4`).
    pub fn predict_raw(&self, x: &[f32; NEXUS_V11_FEATURES]) -> NexusV11RawOutput {
        let p = self.forward_one(x);
        let mut xf = [0.0f32; NEXUS_V11_FEATURES];
        for i in 0..NEXUS_V11_FEATURES {
            xf[i] = x[i] * self.sign_mask[i];
        }
        let n = self.forward_one(&xf);
        NexusV11RawOutput {
            logits: [
                0.5 * (p.logits[0] + n.logits[1]),
                0.5 * (p.logits[1] + n.logits[0]),
                0.5 * (p.logits[2] + n.logits[2]),
            ],
            q_2x: [0.5 * (p.q_2x[0] + n.q_2x[1]), 0.5 * (p.q_2x[1] + n.q_2x[0])],
            cvar_25: [0.5 * (p.cvar_25[0] + n.cvar_25[1]), 0.5 * (p.cvar_25[1] + n.cvar_25[0])],
            mfe: [0.5 * (p.mfe[0] + n.mfe[1]), 0.5 * (p.mfe[1] + n.mfe[0])],
        }
    }

    pub fn predict(&self, x: &[f32; NEXUS_V11_FEATURES]) -> ([f64; 3], NexusV11RawOutput) {
        let raw = self.predict_raw(x);
        let m = raw.logits[0].max(raw.logits[1]).max(raw.logits[2]);
        let e0 = ((raw.logits[0] - m) as f64).exp();
        let e1 = ((raw.logits[1] - m) as f64).exp();
        let e2 = ((raw.logits[2] - m) as f64).exp();
        let s = (e0 + e1 + e2).max(1e-12);
        ([e0 / s, e1 / s, e2 / s], raw)
    }

    pub fn is_liquid_session(&self, symbol: &str, bar_ts: i64) -> bool {
        let norm = symbol.trim().to_ascii_uppercase();
        if CRYPTO_SYMS.contains(&norm.as_str()) {
            return true;
        }
        let hr = ((bar_ts.rem_euclid(86_400)) / 3600) as u8;
        !self.skip_roll_hours_utc.contains(&hr)
    }

    /// Full Wave 9/10/11 XL Dual-Loop decision with optional explicit multi-timeframe back-data
    /// (`m15_bars`, `h4_bars`, `d1_bars`), distributional CVaR/MFE utility, Empirical Bayes hurdles,
    /// spread-spike/session gate, and Learner-1 veto-only memory graph.
    #[allow(clippy::too_many_arguments)]
    pub fn decide_with_mtf_memory<B: OhlcvBar>(
        &self,
        symbol: &str,
        tier: &str,
        bars_h1: &[B],
        m15_bars: Option<&[B]>,
        h4_bars: Option<&[B]>,
        d1_bars: Option<&[B]>,
        peer1: Option<(&[B], f64)>,
        peer2: Option<(&[B], f64)>,
        macro_snap: Option<&GlobalMacroSnapshot>,
        real_spread: Option<f64>,
        spread_baseline: Option<f64>,
        memory: Option<&LearnerMemoryGraph>,
    ) -> Result<NexusV11Decision, String> {
        let norm_sym = symbol.trim().to_ascii_uppercase();
        let last_ts = bars_h1.last().map_or(0, OhlcvBar::bar_time);
        let (mut features, atr14) = extract_wave9_72f_mtf(
            &norm_sym,
            bars_h1,
            m15_bars,
            h4_bars,
            d1_bars,
            peer1,
            peer2,
            macro_snap,
            real_spread,
            None,
            self.sl_atr_mult,
        )
        .ok_or_else(|| "need at least 60 closed H1 bars for Nexus v11 EdgePro".to_string())?;

        // Wave 12/13 EdgeXL uses `[66..70]=TickMicro (0.0 fallback, trained with 25% modality dropout)`,
        // `[70]=is_crypto`, `[71]=log(causal_spr2x_r / 0.08)`.
        if self.version.contains("wave12") || self.version.contains("wave13") {
            let is_crypto = if CRYPTO_SYMS.contains(&norm_sym.as_str()) { 1.0f32 } else { 0.0f32 };
            let spr_log = features[71].clamp(-2.0, 2.5);
            features[66] = 0.0;
            features[67] = 0.0;
            features[68] = 0.0;
            features[69] = 0.0;
            features[70] = is_crypto;
            features[71] = spr_log;
        }

        let risk = (self.sl_atr_mult * atr14).max(1e-9);
        let spr_2x_r = real_spread
            .filter(|s| s.is_finite() && *s >= 0.0)
            .map_or(0.0, |s| 2.0 * s / risk);
        let spr_spike = match (real_spread, spread_baseline) {
            (Some(s), Some(base)) if s.is_finite() && base.is_finite() && s >= 0.0 && base > 1e-12 => {
                Some((s / base).clamp(0.0, 10.0))
            }
            _ => None,
        };

        let op = self.operating_points.get(tier).cloned().unwrap_or_default();
        let (probs, raw) = self.predict(&features);

        let mut u_b = (raw.q_2x[0] as f64)
            - op.cvar_pen * (-(raw.cvar_25[0] as f64) - 0.55).max(0.0)
            + op.mfe_w * ((raw.mfe[0] as f64) - 1.2);
        let mut u_s = (raw.q_2x[1] as f64)
            - op.cvar_pen * (-(raw.cvar_25[1] as f64) - 0.55).max(0.0)
            + op.mfe_w * ((raw.mfe[1] as f64) - 1.2);

        let mut memory_applied = false;
        if let Some(graph) = memory {
            let hr = ((last_ts.rem_euclid(86_400)) / 3600) as u8;
            let sess = if hr >= 21 || hr < 1 { 3 } else if hr < 7 { 0 } else if hr < 13 { 1 } else { 2 };
            let vol_b = if features[13] < -0.25 { 0 } else if features[13] < 0.15 { 1 } else if features[13] < 0.45 { 2 } else { 3 };
            let fp8: [f32; FINGERPRINT_DIM] = [
                features[0], features[2], features[7], features[8],
                features[11], features[13], features[14], features[16],
            ];
            let mem = graph.retrieve_context(&norm_sym, sess, vol_b, &fp8, last_ts);
            if mem.regime_trust > 1e-4 || mem.regime_shift_detected {
                let (ub, us) = dory_learner_veto_adjust_v11(u_b, u_s, &mem);
                u_b = ub;
                u_s = us;
                memory_applied = true;
            }
        }

        let thr_sym = op.edge_thr + op.market_eb_hurdles.get(&norm_sym).copied().unwrap_or(0.0);
        let spike_exceeded = match (spr_spike, op.max_spread_spike) {
            (Some(sp), Some(lim)) if sp > lim => Some((sp, lim)),
            _ => None,
        };

        let mut gated_reason = None;
        let action = if !self.is_liquid_session(&norm_sym, last_ts) {
            gated_reason = Some("illiquid NY rollover session blocked".into());
            "WAIT"
        } else if spr_2x_r > op.max_2x_spr_r {
            gated_reason = Some(format!(
                "2x spread drag ({spr_2x_r:.3}R) exceeds max_2x_spr_r ({:.3}R)",
                op.max_2x_spr_r
            ));
            "WAIT"
        } else if let Some((sp, lim)) = spike_exceeded {
            gated_reason = Some(format!(
                "relative spread spike ({sp:.2}x) exceeds max_spread_spike ({lim:.2}x)"
            ));
            "WAIT"
        } else if u_b >= thr_sym && u_b > u_s + 0.02 {
            "BUY"
        } else if u_s >= thr_sym && u_s > u_b + 0.02 {
            "SELL"
        } else {
            "WAIT"
        };

        let r4 = |v: f64| (v * 10_000.0).round() / 10_000.0;
        Ok(NexusV11Decision {
            symbol: norm_sym,
            tier: tier.to_string(),
            version: self.version.clone(),
            model_name: self.model_name.clone(),
            action: action.to_string(),
            probs: [r4(probs[0]), r4(probs[1]), r4(probs[2])],
            expected_r_2x: [r4(raw.q_2x[0] as f64), r4(raw.q_2x[1] as f64)],
            utility_2x: [r4(u_b), r4(u_s)],
            cvar_25: [r4(raw.cvar_25[0] as f64), r4(raw.cvar_25[1] as f64)],
            mfe: [r4(raw.mfe[0] as f64), r4(raw.mfe[1] as f64)],
            gated_reason,
            atr14,
            spread_2x_r: r4(spr_2x_r),
            memory_applied,
            features: features.to_vec(),
        })
    }

    /// Backward-compatible wrapper calling [`Self::decide_with_mtf_memory`] with `h4_bars = None, d1_bars = None`.
    #[allow(clippy::too_many_arguments)]
    pub fn decide_with_memory<B: OhlcvBar>(
        &self,
        symbol: &str,
        tier: &str,
        bars_h1: &[B],
        m15_bars: Option<&[B]>,
        peer1: Option<(&[B], f64)>,
        peer2: Option<(&[B], f64)>,
        macro_snap: Option<&GlobalMacroSnapshot>,
        real_spread: Option<f64>,
        spread_baseline: Option<f64>,
        memory: Option<&LearnerMemoryGraph>,
    ) -> Result<NexusV11Decision, String> {
        self.decide_with_mtf_memory(
            symbol, tier, bars_h1, m15_bars, None, None, peer1, peer2, macro_snap, real_spread, spread_baseline, memory,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AiBar;

    fn synth_h1(n: usize, start_ts: i64, phase: f64) -> Vec<AiBar> {
        let mut out = Vec::with_capacity(n);
        let mut c = 100.0;
        for i in 0..n {
            let d = (i as f64 * 0.19 + phase).sin() * 0.45 + 0.02;
            let o = c;
            c += d;
            out.push(AiBar {
                time: start_ts + (i as i64) * 3600,
                open: o,
                high: o.max(c) + 0.35,
                low: o.min(c) - 0.35,
                close: c,
                volume: 150.0 + ((i % 7) as f64) * 20.0,
            });
        }
        out
    }

    fn dummy_v11_model() -> NexusV11EdgeProModel {
        let f = NEXUS_V11_FEATURES;
        let nf = 2usize;
        let d = 16usize;
        let plr_in = f * (2 * nf + 1);
        let mut ops = HashMap::new();
        let mut eb = HashMap::new();
        eb.insert("AUDUSD".into(), 0.05);
        ops.insert(
            "hft_active".into(),
            Wave9OperatingPoint {
                edge_thr: 0.04,
                rolling_rank_thr: Some(0.89),
                max_2x_spr_r: 0.18,
                cvar_pen: 0.08,
                mfe_w: 0.03,
                max_spread_spike: Some(2.25),
                market_eb_hurdles: eb,
            },
        );
        NexusV11EdgeProModel {
            version: "nexus-v11-wave9-test".into(),
            model_name: "Test-V11-EdgePro".into(),
            feat_dim: f,
            n_freq: nf,
            d_model: d,
            n_loops: 6,
            student_params: 0,
            teacher_params: 0,
            sl_atr_mult: 1.60,
            tp_atr_mult: 3.20,
            horizon_bars: 36,
            skip_roll_hours_utc: vec![21, 22, 23, 0],
            operating_points: ops,
            sign_mask: nexus_v11_sign_mask().to_vec(),
            plr_freq: (0..f * nf).map(|i| ((i % 7) as f32 - 3.0) * 0.12).collect(),
            plr_proj_weight: (0..d * plr_in).map(|i| ((i % 11) as f32 - 5.0) * 0.01).collect(),
            plr_proj_bias: vec![0.01; d],
            loop_norm_w: vec![1.0; d],
            loop_fc1_a_weight: (0..d * 2 * d).map(|i| ((i % 9) as f32 - 4.0) * 0.02).collect(),
            loop_fc1_a_bias: vec![0.0; d],
            loop_fc1_b_weight: (0..d * 2 * d).map(|i| ((i % 7) as f32 - 3.0) * 0.02).collect(),
            loop_fc1_b_bias: vec![0.01; d],
            loop_fc2_weight: (0..d * d).map(|i| ((i % 5) as f32 - 2.0) * 0.02).collect(),
            loop_fc2_bias: vec![0.0; d],
            loop_gate_weight: (0..d * 2 * d).map(|i| ((i % 7) as f32 - 3.0) * 0.02).collect(),
            loop_gate_bias: vec![-0.2; d],
            head_cls_weight: (0..3 * d).map(|i| ((i % 7) as f32 - 3.0) * 0.05).collect(),
            head_cls_bias: vec![0.02, -0.02, 0.1],
            head_q_weight: (0..2 * d).map(|i| ((i % 5) as f32 - 2.0) * 0.04).collect(),
            head_q_bias: vec![0.05, 0.05],
            head_cvar_weight: (0..2 * d).map(|i| ((i % 5) as f32 - 2.0) * 0.03).collect(),
            head_cvar_bias: vec![-0.65, -0.65],
            head_mfe_weight: (0..2 * d).map(|i| ((i % 5) as f32 - 2.0) * 0.03).collect(),
            head_mfe_bias: vec![0.8, 0.8],
            skip_cls_weight: (0..3 * f).map(|i| ((i % 9) as f32 - 4.0) * 0.01).collect(),
            skip_cls_bias: vec![0.0; 3],
            skip_q_weight: (0..2 * f).map(|i| ((i % 7) as f32 - 3.0) * 0.01).collect(),
            skip_q_bias: vec![0.0; 2],
            exit_policy: NexusExitPolicy::default(),
            oos_summary: None,
            parity_sample_x: Vec::new(),
            parity_sample_logits: Vec::new(),
            parity_sample_q: Vec::new(),
            parity_sample_cvar: Vec::new(),
            parity_sample_mfe: Vec::new(),
            exit_parity_sample_x: Vec::new(),
            exit_parity_sample_y: Vec::new(),
        }
    }

    #[test]
    fn nexus_v11_exact_sign_equivariance_and_gates() {
        let model = dummy_v11_model();
        assert!(model.is_valid());
        let mask = nexus_v11_sign_mask();
        let mut x = [0.0f32; NEXUS_V11_FEATURES];
        for i in 0..NEXUS_V11_FEATURES {
            x[i] = ((i as f32 * 0.41).sin()) * 0.85;
        }
        let mut xf = [0.0f32; NEXUS_V11_FEATURES];
        for i in 0..NEXUS_V11_FEATURES {
            xf[i] = x[i] * mask[i];
        }
        let a = model.predict_raw(&x);
        let b = model.predict_raw(&xf);
        assert!((a.logits[0] - b.logits[1]).abs() < 1e-5);
        assert!((a.logits[1] - b.logits[0]).abs() < 1e-5);
        assert!((a.logits[2] - b.logits[2]).abs() < 1e-5);
        assert!((a.q_2x[0] - b.q_2x[1]).abs() < 1e-5);
        assert!((a.q_2x[1] - b.q_2x[0]).abs() < 1e-5);
        assert!((a.cvar_25[0] - b.cvar_25[1]).abs() < 1e-5);
        assert!((a.mfe[0] - b.mfe[1]).abs() < 1e-5);

        let liquid_start = 1_735_000_000 - (1_735_000_000 % 86_400) + 10 * 3600;
        let bars = synth_h1(120, liquid_start, 0.0);
        let dec = model
            .decide_with_memory("EURUSD", "hft_active", &bars, None, None, None, None, Some(0.03), Some(0.01), None)
            .expect("decision");
        assert_eq!(dec.action, "WAIT");
        assert!(dec.gated_reason.as_deref().unwrap_or("").contains("spread spike"));
    }

    #[test]
    fn wave9_72f_extractor_is_strictly_causal() {
        let start = 1_735_000_000;
        let mut bars = synth_h1(140, start, 0.0);
        let mac = GlobalMacroSnapshot {
            vix_z: 0.4, vix_r5: -0.1, dxy_r5: 0.25, tnx_r10: 0.15,
            hyg_tlt_r10: 0.3, spx_r10: 0.5, gold_oil_r10: -0.2, macro_disp: 0.6,
        };
        let (f1, _) = extract_wave9_72f("USDJPY", &bars[..100], None, None, None, Some(&mac), Some(0.02), None, 1.60).unwrap();
        for b in &mut bars[100..] {
            b.close *= 9.0;
            b.high *= 9.0;
        }
        let (f2, _) = extract_wave9_72f("USDJPY", &bars[..100], None, None, None, Some(&mac), Some(0.02), None, 1.60).unwrap();
        assert_eq!(f1, f2);
        assert_eq!(f1[66], 1.0); // FX major
        assert_eq!(f1[67], 1.0); // JPY cross
        assert_eq!(f1[68], 0.0); // not crypto

        // Verify explicit H4 & D1 deep back-data override is strictly causal (ignores same/future buckets)
        let last_ts = bars[99].time;
        let mut d1_bars: Vec<AiBar> = (0..60)
            .map(|i| AiBar {
                time: last_ts - ((55 - i) as i64) * 86_400,
                open: 100.0 + i as f64 * 0.3,
                high: 101.0 + i as f64 * 0.3,
                low: 99.0 + i as f64 * 0.3,
                close: 100.2 + i as f64 * 0.3,
                volume: 500.0,
            })
            .collect();
        let (fm1, _) = extract_wave9_72f_mtf("USDJPY", &bars[..100], None, None, Some(&d1_bars), None, None, Some(&mac), Some(0.02), None, 1.60).unwrap();
        for b in &mut d1_bars {
            if b.time.div_euclid(86_400) >= last_ts.div_euclid(86_400) {
                b.close *= 9.0;
                b.high *= 9.0;
            }
        }
        let (fm2, _) = extract_wave9_72f_mtf("USDJPY", &bars[..100], None, None, Some(&d1_bars), None, None, Some(&mac), Some(0.02), None, 1.60).unwrap();
        assert_eq!(fm1, fm2);
        assert_ne!(fm1[28..36], f1[28..36]);

        // Verify exact price-inversion sign-mask symmetry on explicit HTF 8f extractor
        let inv_d1: Vec<AiBar> = d1_bars
            .iter()
            .map(|b| AiBar {
                time: b.time,
                open: 300.0 - b.open,
                high: 300.0 - b.low,
                low: 300.0 - b.high,
                close: 300.0 - b.close,
                volume: b.volume,
            })
            .collect();
        let lb = bars[99];
        let h_orig = extract_explicit_htf_8f(&d1_bars, last_ts, lb.high, lb.low, lb.close, 86_400).unwrap();
        let h_inv = extract_explicit_htf_8f(&inv_d1, last_ts, 300.0 - lb.low, 300.0 - lb.high, 300.0 - lb.close, 86_400).unwrap();
        let htf_mask = [-1.0f32, -1.0, -1.0, -1.0, -1.0, 1.0, -1.0, -1.0];
        for k in 0..8 {
            assert!(
                (h_inv[k] - h_orig[k] * htf_mask[k]).abs() < 1e-5,
                "HTF feature {k} violated price-inversion symmetry: orig={} inv={}",
                h_orig[k],
                h_inv[k]
            );
        }
    }

    #[test]
    fn causal_rolling_rank_gate_and_clusters_behave_causally() {
        let mut gate = CausalRollingRankGate::new(200);
        for i in 0..80 {
            assert_eq!(gate.push_and_quantile(i as f64 * 0.01), 0.5);
        }
        // Strictly past values are 0.00..0.79; a new peak 1.50 must rank at 1.0, a trough -1.0 at 0.0
        assert!((gate.push_and_quantile(1.50) - 1.0).abs() < 1e-9);
        assert!(gate.push_and_quantile(-1.0) <= 1e-9);
        assert_eq!(cluster_of_symbol("EURUSD"), "FX_USD");
        assert_eq!(cluster_of_symbol("USDJPY"), "JPY");
        assert_eq!(cluster_of_symbol("BTCUSD"), "CRYPTO");
        assert_eq!(cluster_of_symbol("NAS100"), "INDICES");
        assert_eq!(cluster_of_symbol("XAUUSD"), "METALS");
    }

    #[test]
    fn installed_wave9_v11_edge_pro_matches_pytorch_parity_when_present() {
        let Some(model) = NexusV11EdgeProModel::load_installed() else {
            return;
        };
        assert!(model.is_valid());
        assert!(!model.parity_sample_x.is_empty());
        for (idx, sx) in model.parity_sample_x.iter().enumerate() {
            let mut arr = [0.0f32; NEXUS_V11_FEATURES];
            arr.copy_from_slice(sx);
            let got = model.predict_raw(&arr);
            for k in 0..3 {
                assert!((got.logits[k] - model.parity_sample_logits[idx][k]).abs() < 1e-4);
            }
            for k in 0..2 {
                assert!((got.q_2x[k] - model.parity_sample_q[idx][k]).abs() < 1e-4);
                assert!((got.cvar_25[k] - model.parity_sample_cvar[idx][k]).abs() < 1e-4);
                assert!((got.mfe[k] - model.parity_sample_mfe[idx][k]).abs() < 1e-4);
            }
        }
        if let Some(vnet) = model.exit_policy.value_net.as_ref() {
            assert!(vnet.is_valid());
            for (ex, &ey) in model.exit_parity_sample_x.iter().zip(&model.exit_parity_sample_y) {
                let mut arr = [0.0f64; 12];
                arr.copy_from_slice(ex);
                assert!((vnet.predict(&arr) - ey).abs() < 1e-4);
            }
        }
    }
}
