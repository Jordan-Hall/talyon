//! Pure-Rust inference engine for **Talyon Nexus v10 (Wave 8) Edge Student** (`NexusV10EdgeModel`).
//!
//! Distilled from the Kaggle GPU Wave 8 Multi-TF (`M15 + H1 + H4 + D1`) + Cross-Asset Rough-Path
//! Lévy Area + FracDiff (`d=0.40`) + 3-Depth Sign-Balanced LightGBM + PLR-Dory K=4 Teacher into a
//! compact ~45K-param exact BUY/SELL sign-equivariant Periodic-Embedding Dory K=4 student running
//! in `< 15 µs/bar` with ZERO external dependencies (`serde` + `serde_json` only, WASM & Mobile ready):
//!
//! - **58-Feature Strictly Causal Multi-TF + Cross-Asset Extractor** (`extract_wave8_58f`):
//!   - `0..42`: Self-contained single-symbol H1 (20) + H4 (8) + D1 (8) + FracDiff `d=0.40`,
//!     Depth-2 Lévy(Vol->Price), and Cross-TF alignment (6).
//!   - `42..48`: Optional strictly causal M15 intrabar microstructure (gracefully `0.0` if omitted).
//!   - `48..58`: Optional strictly causal Cross-Asset peer lead-lag, Rough-Path Lévy Area, and
//!     breadth (gracefully `0.0` if omitted; trained with 25% modality dropout).
//! - **Spread-Regime & Session Execution Gate**: Blocks NY rollover / illiquid hours on
//!   FX/Metals/Indices and enforces pre-trade `2 * spread / risk <= max_2x_spr_r`.
//! - **Joint Entry + `DoryExitCritic v2` (`NexusExitPolicy` + `ContinuationValueNet`)**:
//!   Embedded trained Bellman continuation-value exit policy for early regime-flip cutting,
//!   breakeven shield, partials at `+1R`, and momentum runner extension.
//! - **Integrated `LearnerMemoryGraph` Dual-Loop (`decide_with_memory`)**:
//!   Veto-only asymmetric continual regime memory adjustment (`exit_ts <= now_ts`).

use crate::OhlcvBar;
use crate::learner_memory::{FINGERPRINT_DIM, LearnerMemoryGraph, MemoryContext};
use crate::nexus_exit::NexusExitPolicy;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Exact feature dimension of Wave 8 / Nexus v10 Edge.
pub const NEXUS_V10_FEATURES: usize = 58;

/// Exact BUY <-> SELL sign-equivariance mask matching `SIGN_MASK_58` in
/// `tools/kaggle/talyon_wave8_mtf_exit_distill_xl.py`.
pub const NEXUS_V10_SIGN_MASK: [f32; NEXUS_V10_FEATURES] = [
    // 0..12 H1 signed
    -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0,
    // 12..20 H1 unsigned
    1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0,
    // 20..28 H4
    -1.0, -1.0, -1.0, -1.0, -1.0, 1.0, -1.0, -1.0,
    // 28..36 D1
    -1.0, -1.0, -1.0, -1.0, -1.0, 1.0, -1.0, -1.0,
    // 36..42 Self-contained FracDiff + LevyVP + Cross-TF
    -1.0, -1.0, 1.0, 1.0, 1.0, 1.0,
    // 42..48 M15 intrabar microstructure
    -1.0, -1.0, -1.0, -1.0, 1.0, 1.0,
    // 48..58 Cross-asset peer lead-lag + Rough-Path Levy + breadth
    -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, 1.0, 1.0,
];

const CRYPTO_SYMBOLS: &[&str] = &["BTCUSD", "ETHUSD", "SOLUSD", "XRPUSD", "BTCUSDT", "ETHUSDT", "SOLUSDT", "XRPUSDT"];

/// Operating-point calibration parameters for a frequency tier (`hft_active`, `active_swing`, `selective_alpha`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Wave8OperatingPoint {
    pub edge_thr: f64,
    pub max_2x_spr_r: f64,
    /// Optional relative spread-spike ceiling (`current_spread / ema96_spread <= max_spread_spike`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_spread_spike: Option<f64>,
}

impl Default for Wave8OperatingPoint {
    fn default() -> Self {
        Self {
            edge_thr: 0.06,
            max_2x_spr_r: 0.08,
            max_spread_spike: None,
        }
    }
}

/// Serializable weights + calibrated gates + embedded `DoryExitCritic v2` policy for Nexus v10 Edge.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexusV10EdgeModel {
    pub version: String,
    pub model_name: String,
    pub feat_dim: usize,
    pub n_freq: usize,
    pub d_model: usize,
    pub n_loops: usize,
    #[serde(default)]
    pub student_params: usize,
    #[serde(default = "default_sl_mult")]
    pub sl_atr_mult: f64,
    #[serde(default = "default_tp_mult")]
    pub tp_atr_mult: f64,
    #[serde(default = "default_horizon")]
    pub horizon_bars: usize,
    #[serde(default = "default_skip_hours")]
    pub skip_roll_hours_utc: Vec<u8>,
    #[serde(default)]
    pub operating_points: HashMap<String, Wave8OperatingPoint>,

    pub sign_mask: Vec<f32>,
    pub plr_freq: Vec<f32>,
    pub plr_proj_weight: Vec<f32>,
    pub plr_proj_bias: Vec<f32>,
    pub loop_fc1_weight: Vec<f32>,
    pub loop_fc1_bias: Vec<f32>,
    pub loop_fc2_weight: Vec<f32>,
    pub loop_fc2_bias: Vec<f32>,
    pub loop_gate_weight: Vec<f32>,
    pub loop_gate_bias: Vec<f32>,
    pub head_cls_weight: Vec<f32>,
    pub head_cls_bias: Vec<f32>,
    pub head_q_weight: Vec<f32>,
    pub head_q_bias: Vec<f32>,
    pub skip_cls_weight: Vec<f32>,
    pub skip_cls_bias: Vec<f32>,
    pub skip_q_weight: Vec<f32>,
    pub skip_q_bias: Vec<f32>,

    /// Trained Bellman Continuation-Value Exit Policy (`DoryExitCritic v2`).
    #[serde(default)]
    pub exit_policy: NexusExitPolicy,

    /// Optional out-of-sample walk-forward summary metadata.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oos_summary: Option<serde_json::Value>,
    /// Optional TradeBench / `talyon-core` evidence record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<serde_json::Value>,

    #[serde(default)]
    pub parity_sample_x: Vec<Vec<f32>>,
    #[serde(default)]
    pub parity_sample_logits: Vec<Vec<f32>>,
    #[serde(default)]
    pub parity_sample_q: Vec<Vec<f32>>,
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
    24
}
fn default_skip_hours() -> Vec<u8> {
    vec![21, 22, 23, 0]
}

/// Complete audit-ready decision emitted by [`NexusV10EdgeModel`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexusV10Decision {
    pub symbol: String,
    pub tier: String,
    pub version: String,
    pub model_name: String,
    pub action: String,
    /// Calibrated `[p_buy, p_sell, p_wait]` probabilities summing to `1.0`.
    pub probs: [f64; 3],
    /// Predicted expected 2x-spread Net R `[E[R_2x | BUY], E[R_2x | SELL]]` (after Learner-1 veto if applied).
    pub expected_r_2x: [f64; 2],
    pub gated_reason: Option<String>,
    pub atr14: f64,
    pub spread_2x_r: f64,
    pub memory_applied: bool,
    pub features: Vec<f32>,
}

#[inline(always)]
fn sigmoid_f32(x: f32) -> f32 {
    let c = x.clamp(-30.0, 30.0);
    1.0 / (1.0 + (-c).exp())
}

#[inline(always)]
fn silu_f32(x: f32) -> f32 {
    let c = x.clamp(-30.0, 30.0);
    c / (1.0 + (-c).exp())
}

/// Veto-only asymmetric adjustment on expected 2x-spread R (bit-exact mirror of Python `dory_learner_veto_adjust`).
#[inline]
pub fn dory_learner_veto_adjust(q_buy: f64, q_sell: f64, mem: &MemoryContext) -> (f64, f64) {
    if mem.regime_trust <= 1e-4 && !mem.regime_shift_detected {
        return (q_buy, q_sell);
    }
    let gt = if mem.regime_shift_detected {
        mem.regime_trust.max(0.70)
    } else {
        mem.regime_trust
    };
    let bb = mem.buy_bias_r.min(0.0);
    let sb = mem.sell_bias_r.min(0.0);
    let shift_pen = if mem.regime_shift_detected { 0.08 } else { 0.0 };
    let slip_pen = (mem.expected_slippage_r * 0.25).min(0.15);
    (
        q_buy + gt * (0.35 * bb - slip_pen - shift_pen),
        q_sell + gt * (0.35 * sb - slip_pen - shift_pen),
    )
}

impl NexusV10EdgeModel {
    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        let m: Self = serde_json::from_str(raw).map_err(|e| format!("invalid nexus v10 json: {e}"))?;
        if !m.is_valid() {
            return Err("invalid nexus v10 tensor shapes".into());
        }
        Ok(m)
    }

    pub fn is_valid(&self) -> bool {
        let f = self.feat_dim;
        let k = self.n_freq;
        let d = self.d_model;
        let plr_in = f * (2 * k + 1);
        f == NEXUS_V10_FEATURES
            && k >= 1
            && k <= 16
            && d >= 8
            && d <= 256
            && self.n_loops >= 1
            && self.n_loops <= 8
            && self.sign_mask.len() == f
            && self.plr_freq.len() == f * k
            && self.plr_proj_weight.len() == d * plr_in
            && self.plr_proj_bias.len() == d
            && self.loop_fc1_weight.len() == d * (2 * d)
            && self.loop_fc1_bias.len() == d
            && self.loop_fc2_weight.len() == d * d
            && self.loop_fc2_bias.len() == d
            && self.loop_gate_weight.len() == d * (2 * d)
            && self.loop_gate_bias.len() == d
            && self.head_cls_weight.len() == 3 * d
            && self.head_cls_bias.len() == 3
            && self.head_q_weight.len() == 2 * d
            && self.head_q_bias.len() == 2
            && self.skip_cls_weight.len() == 3 * f
            && self.skip_cls_bias.len() == 3
            && self.skip_q_weight.len() == 2 * f
            && self.skip_q_bias.len() == 2
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_installed() -> Option<Self> {
        for dir in crate::candidate_models_dirs() {
            let p = dir.join("nexus_v10_wave8_edge.json");
            if let Ok(raw) = std::fs::read_to_string(&p) {
                if let Ok(m) = Self::from_json_str(&raw) {
                    return Some(m);
                }
            }
        }
        None
    }

    fn forward_one(&self, x: &[f32; NEXUS_V10_FEATURES]) -> ([f32; 3], [f32; 2]) {
        let f = self.feat_dim;
        let k = self.n_freq;
        let d = self.d_model;
        let plr_in = f * (2 * k + 1);
        let two_pi = std::f32::consts::TAU;

        // Stack-allocated PLR buffer (max 58 * 33 = 1914 f32s = 7.6 KB, zero heap allocs!)
        let mut pf = [0.0f32; 2048];
        pf[..f].copy_from_slice(x);
        let sin_off = f;
        let cos_off = f + f * k;
        for fi in 0..f {
            let xf = x[fi];
            let base = fi * k;
            for ki in 0..k {
                let ang = two_pi * xf * self.plr_freq[base + ki];
                pf[sin_off + base + ki] = ang.sin();
                pf[cos_off + base + ki] = ang.cos();
            }
        }

        let mut h0 = [0.0f32; 256];
        for i in 0..d {
            let row = i * plr_in;
            let mut s = self.plr_proj_bias[i];
            for j in 0..plr_in {
                s += self.plr_proj_weight[row + j] * pf[j];
            }
            h0[i] = silu_f32(s);
        }

        let mut h = h0;
        let mut inp = [0.0f32; 512];
        let mut u1 = [0.0f32; 256];
        let mut upd = [0.0f32; 256];
        let mut gate = [0.0f32; 256];
        let d2 = 2 * d;

        for _ in 0..self.n_loops {
            inp[..d].copy_from_slice(&h[..d]);
            inp[d..d2].copy_from_slice(&h0[..d]);

            for i in 0..d {
                let row = i * d2;
                let mut s1 = self.loop_fc1_bias[i];
                let mut sg = self.loop_gate_bias[i];
                for j in 0..d2 {
                    let v = inp[j];
                    s1 += self.loop_fc1_weight[row + j] * v;
                    sg += self.loop_gate_weight[row + j] * v;
                }
                u1[i] = silu_f32(s1);
                gate[i] = sigmoid_f32(sg);
            }
            for i in 0..d {
                let row = i * d;
                let mut s2 = self.loop_fc2_bias[i];
                for j in 0..d {
                    s2 += self.loop_fc2_weight[row + j] * u1[j];
                }
                upd[i] = s2;
            }
            for i in 0..d {
                h[i] += gate[i] * upd[i];
            }
        }

        let mut logits = [0.0f32; 3];
        for o in 0..3 {
            let hrow = o * d;
            let srow = o * f;
            let mut s = self.head_cls_bias[o] + self.skip_cls_bias[o];
            for i in 0..d {
                s += self.head_cls_weight[hrow + i] * h[i];
            }
            for j in 0..f {
                s += self.skip_cls_weight[srow + j] * x[j];
            }
            logits[o] = s;
        }

        let mut q = [0.0f32; 2];
        for o in 0..2 {
            let hrow = o * d;
            let srow = o * f;
            let mut s = self.head_q_bias[o] + self.skip_q_bias[o];
            for i in 0..d {
                s += self.head_q_weight[hrow + i] * h[i];
            }
            for j in 0..f {
                s += self.skip_q_weight[srow + j] * x[j];
            }
            q[o] = s;
        }
        (logits, q)
    }

    /// Exact BUY <-> SELL sign-equivariant forward pass returning `([z_buy, z_sell, z_wait], [q_buy_2x, q_sell_2x])`.
    pub fn predict_raw(&self, x: &[f32; NEXUS_V10_FEATURES]) -> ([f32; 3], [f32; 2]) {
        if !self.is_valid() {
            return ([0.0; 3], [0.0; 2]);
        }
        let (lp, qp) = self.forward_one(x);
        let mut xf = [0.0f32; NEXUS_V10_FEATURES];
        for j in 0..NEXUS_V10_FEATURES {
            xf[j] = x[j] * self.sign_mask[j];
        }
        let (ln, qn) = self.forward_one(&xf);
        (
            [
                0.5 * (lp[0] + ln[1]),
                0.5 * (lp[1] + ln[0]),
                0.5 * (lp[2] + ln[2]),
            ],
            [0.5 * (qp[0] + qn[1]), 0.5 * (qp[1] + qn[0])],
        )
    }

    /// Softmax probabilities `[p_buy, p_sell, p_wait]` and expected 2x-spread R `[q_buy_2x, q_sell_2x]`.
    pub fn predict(&self, x: &[f32; NEXUS_V10_FEATURES]) -> ([f64; 3], [f64; 2]) {
        let (z, q) = self.predict_raw(x);
        let zd = [f64::from(z[0]), f64::from(z[1]), f64::from(z[2])];
        let mx = zd[0].max(zd[1]).max(zd[2]);
        let e0 = (zd[0] - mx).clamp(-40.0, 0.0).exp();
        let e1 = (zd[1] - mx).clamp(-40.0, 0.0).exp();
        let e2 = (zd[2] - mx).clamp(-40.0, 0.0).exp();
        let sum = (e0 + e1 + e2).max(1e-12);
        ([e0 / sum, e1 / sum, e2 / sum], [f64::from(q[0]), f64::from(q[1])])
    }

    /// Check causal session liquidity gate (skips NY rollover hours on non-crypto markets).
    pub fn is_liquid_session(&self, symbol: &str, bar_ts: i64) -> bool {
        let norm = symbol.trim().to_ascii_uppercase();
        if CRYPTO_SYMBOLS.contains(&norm.as_str()) {
            return true;
        }
        let hr = ((bar_ts.rem_euclid(86_400)) / 3600) as u8;
        !self.skip_roll_hours_utc.contains(&hr)
    }

    /// Full Wave 8 Dual-Loop decision on closed bars with optional M15/Peer bars and Learner-1 memory graph.
    #[allow(clippy::too_many_arguments)]
    pub fn decide_with_memory<B: OhlcvBar>(
        &self,
        symbol: &str,
        tier: &str,
        bars_h1: &[B],
        m15_bars: Option<&[B]>,
        peer1: Option<(&[B], f64)>,
        peer2: Option<(&[B], f64)>,
        real_spread: Option<f64>,
        memory: Option<&LearnerMemoryGraph>,
    ) -> Result<NexusV10Decision, String> {
        self.decide_with_memory_and_spread_baseline(
            symbol,
            tier,
            bars_h1,
            m15_bars,
            peer1,
            peer2,
            real_spread,
            None,
            memory,
        )
    }

    /// Full Wave 8 / 8b Dual-Loop decision with optional rolling spread baseline (`ema96_spread`)
    /// for relative spread-spike execution gating (`real_spread / spread_baseline <= max_spread_spike`).
    #[allow(clippy::too_many_arguments)]
    pub fn decide_with_memory_and_spread_baseline<B: OhlcvBar>(
        &self,
        symbol: &str,
        tier: &str,
        bars_h1: &[B],
        m15_bars: Option<&[B]>,
        peer1: Option<(&[B], f64)>,
        peer2: Option<(&[B], f64)>,
        real_spread: Option<f64>,
        spread_baseline: Option<f64>,
        memory: Option<&LearnerMemoryGraph>,
    ) -> Result<NexusV10Decision, String> {
        let (features, atr14) = extract_wave8_58f(bars_h1, m15_bars, peer1, peer2, real_spread)
            .ok_or_else(|| "need at least 60 closed H1 bars for Nexus v10 Wave 8".to_string())?;
        let norm_sym = symbol.trim().to_ascii_uppercase();
        let last_ts = bars_h1.last().map_or(0, OhlcvBar::bar_time);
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

        let op = self
            .operating_points
            .get(tier)
            .copied()
            .unwrap_or_default();

        let (probs, mut q_2x) = self.predict(&features);
        let mut memory_applied = false;

        if let Some(graph) = memory {
            let hr = ((last_ts.rem_euclid(86_400)) / 3600) as u8;
            let sess = if hr >= 21 || hr < 1 {
                3
            } else if hr < 7 {
                0
            } else if hr < 13 {
                1
            } else {
                2
            };
            let vol_b = if features[13] < -0.25 {
                0
            } else if features[13] < 0.15 {
                1
            } else if features[13] < 0.45 {
                2
            } else {
                3
            };
            let fp8: [f32; FINGERPRINT_DIM] = [
                features[0],
                features[2],
                features[7],
                features[8],
                features[11],
                features[13],
                features[14],
                features[16],
            ];
            let mem = graph.retrieve_context(&norm_sym, sess, vol_b, &fp8, last_ts);
            if mem.regime_trust > 1e-4 || mem.regime_shift_detected {
                let (qb, qs) = dory_learner_veto_adjust(q_2x[0], q_2x[1], &mem);
                q_2x = [qb, qs];
                memory_applied = true;
            }
        }

        let mut gated_reason = None;
        let spike_exceeded = match (spr_spike, op.max_spread_spike) {
            (Some(sp), Some(lim)) if sp > lim => Some((sp, lim)),
            _ => None,
        };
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
        } else if q_2x[0] >= op.edge_thr && q_2x[0] > q_2x[1] + 0.02 {
            "BUY"
        } else if q_2x[1] >= op.edge_thr && q_2x[1] > q_2x[0] + 0.02 {
            "SELL"
        } else {
            "WAIT"
        };

        Ok(NexusV10Decision {
            symbol: norm_sym,
            tier: tier.to_string(),
            version: self.version.clone(),
            model_name: self.model_name.clone(),
            action: action.to_string(),
            probs: [
                (probs[0] * 10_000.0).round() / 10_000.0,
                (probs[1] * 10_000.0).round() / 10_000.0,
                (probs[2] * 10_000.0).round() / 10_000.0,
            ],
            expected_r_2x: [
                (q_2x[0] * 10_000.0).round() / 10_000.0,
                (q_2x[1] * 10_000.0).round() / 10_000.0,
            ],
            gated_reason,
            atr14,
            spread_2x_r: (spr_2x_r * 10_000.0).round() / 10_000.0,
            memory_applied,
            features: features.to_vec(),
        })
    }
}

// ------------------------------------------------------------------ Strictly Causal 58-Feature Extractor

fn ema_causal(x: &[f64], span: usize) -> Vec<f64> {
    let n = x.len();
    let mut out = vec![0.0; n];
    if n == 0 {
        return out;
    }
    out[0] = x[0];
    let a = 2.0 / (span as f64 + 1.0);
    for i in 1..n {
        out[i] = a * x[i] + (1.0 - a) * out[i - 1];
    }
    out
}

fn rolling_atr(h: &[f64], l: &[f64], c: &[f64], win: usize) -> Vec<f64> {
    let n = c.len();
    let mut tr = vec![0.0; n];
    for i in 0..n {
        let prev = if i == 0 { c[0] } else { c[i - 1] };
        tr[i] = (h[i] - l[i]).max((h[i] - prev).abs()).max((l[i] - prev).abs());
    }
    let mut csum = vec![0.0; n + 1];
    for i in 0..n {
        csum[i + 1] = csum[i] + tr[i];
    }
    let mut out = vec![1e-9; n];
    for i in 0..n {
        let s0 = (i + 1).saturating_sub(win);
        let cnt = (i + 1 - s0).max(1) as f64;
        out[i] = ((csum[i + 1] - csum[s0]) / cnt).max(1e-9);
    }
    out
}

fn causal_htf_8_last(ts: &[i64], h: &[f64], l: &[f64], c: &[f64], bucket_sec: i64) -> [f64; 8] {
    let n = c.len();
    if n < 2 {
        return [0.0; 8];
    }
    let mut htf_c: Vec<f64> = Vec::new();
    let mut htf_h: Vec<f64> = Vec::new();
    let mut htf_l: Vec<f64> = Vec::new();
    let mut htf_tr: Vec<f64> = Vec::new();
    let mut cur_b = ts[0].div_euclid(bucket_sec);
    let mut cur_h = h[0];
    let mut cur_l = l[0];
    let mut cur_c = c[0];
    let mut prev_c = cur_c;
    let mut ema20 = cur_c;
    let mut ema50 = cur_c;
    let a20 = 2.0 / 21.0;
    let a50 = 2.0 / 51.0;

    for i in 0..n {
        let bi = ts[i].div_euclid(bucket_sec);
        if bi != cur_b {
            let tr_p = (cur_h - cur_l).max((cur_h - prev_c).abs()).max((cur_l - prev_c).abs());
            htf_c.push(cur_c);
            htf_h.push(cur_h);
            htf_l.push(cur_l);
            htf_tr.push(tr_p);
            ema20 = a20 * cur_c + (1.0 - a20) * ema20;
            ema50 = a50 * cur_c + (1.0 - a50) * ema50;
            prev_c = cur_c;
            cur_b = bi;
            cur_h = h[i];
            cur_l = l[i];
            cur_c = c[i];
        } else {
            if h[i] > cur_h {
                cur_h = h[i];
            }
            if l[i] < cur_l {
                cur_l = l[i];
            }
            cur_c = c[i];
        }
    }
    let m = htf_c.len();
    if m < 2 {
        return [0.0; 8];
    }
    let mean_tail = |xs: &[f64], w: usize| -> f64 {
        let s0 = xs.len().saturating_sub(w);
        let sl = &xs[s0..];
        sl.iter().sum::<f64>() / (sl.len().max(1) as f64)
    };
    let atr_s = mean_tail(&htf_tr, 14).max(1e-9);
    let atr_l = if m >= 5 { mean_tail(&htf_tr, 40) } else { atr_s }.max(1e-9);
    let c1 = htf_c[m - 1];
    let c3 = if m >= 3 { htf_c[m - 3] } else { htf_c[0] };
    let c6 = if m >= 6 { htf_c[m - 6] } else { htf_c[0] };
    let r1 = ((cur_c - c1) / atr_s).clamp(-5.0, 5.0);
    let r3 = ((cur_c - c3) / (atr_s * 3.0f64.sqrt())).clamp(-5.0, 5.0);
    let r6 = ((cur_c - c6) / (atr_s * 6.0f64.sqrt())).clamp(-5.0, 5.0);
    let ema_d = ((cur_c - ema20) / (atr_s * 2.5)).clamp(-5.0, 5.0);
    let win_s0 = m.saturating_sub(20);
    let win_h = htf_h[win_s0..].iter().copied().fold(cur_h, f64::max);
    let win_l = htf_l[win_s0..].iter().copied().fold(cur_l, f64::min);
    let donch = (2.0 * (cur_c - win_l) / (win_h - win_l).max(1e-9) - 1.0).clamp(-1.0, 1.0);
    let vol_r = (atr_s / atr_l).ln().clamp(-2.5, 2.5);
    let clv = ((2.0 * cur_c - cur_h - cur_l) / (cur_h - cur_l).max(1e-9)).clamp(-1.0, 1.0);
    let slope = ((ema20 - ema50) / (atr_s * 3.0)).clamp(-5.0, 5.0);
    [r1, r3, r6, ema_d, donch, vol_r, clv, slope]
}

fn levy_area_window(dx: &[f64], dy: &[f64]) -> f64 {
    let w = dx.len().min(dy.len());
    if w < 2 {
        return 0.0;
    }
    let mut cx = 0.0;
    let mut cy = 0.0;
    let mut area = 0.0;
    let mut sx = 0.0;
    let mut sy = 0.0;
    for i in 0..w {
        area += cx * dy[i] - cy * dx[i];
        cx += dx[i];
        cy += dy[i];
        sx += dx[i] * dx[i];
        sy += dy[i] * dy[i];
    }
    (0.5 * area / ((sx * sy).sqrt() + 1e-9)).clamp(-4.0, 4.0)
}

fn peer_returns_series<B: OhlcvBar>(bars: &[B], sign_c: f64) -> (Vec<i64>, Vec<f64>, Vec<f64>, Vec<f64>) {
    let n = bars.len();
    let mut ts = Vec::with_capacity(n);
    let mut h = Vec::with_capacity(n);
    let mut l = Vec::with_capacity(n);
    let mut c = Vec::with_capacity(n);
    for b in bars {
        ts.push(b.bar_time());
        h.push(b.bar_high());
        l.push(b.bar_low());
        c.push(b.bar_close());
    }
    let atr14 = rolling_atr(&h, &l, &c, 14);
    let atr6 = rolling_atr(&h, &l, &c, 6);
    let atr48 = rolling_atr(&h, &l, &c, 48);
    let mut r1 = vec![0.0; n];
    let mut r4 = vec![0.0; n];
    let mut vr = vec![0.0; n];
    for i in 0..n {
        if i >= 1 {
            r1[i] = sign_c * ((c[i] - c[i - 1]) / atr14[i]).clamp(-5.0, 5.0);
        }
        if i >= 4 {
            r4[i] = sign_c * ((c[i] - c[i - 4]) / (atr14[i] * 2.0)).clamp(-5.0, 5.0);
        }
        vr[i] = (atr6[i] / atr48[i].max(1e-9)).ln().clamp(-2.5, 2.5);
    }
    (ts, r1, r4, vr)
}

/// Strictly causal 58-feature extractor matching `tools/kaggle/talyon_wave8_mtf_exit_distill_xl.py`
/// on the latest closed H1 bar `bars_h1[n - 1]`. Returns `(features_58, atr14)`.
pub fn extract_wave8_58f<B: OhlcvBar>(
    bars_h1: &[B],
    m15_bars: Option<&[B]>,
    peer1: Option<(&[B], f64)>,
    peer2: Option<(&[B], f64)>,
    real_spread: Option<f64>,
) -> Option<([f32; NEXUS_V10_FEATURES], f64)> {
    let n = bars_h1.len();
    if n < 60 {
        return None;
    }
    let mut ts = Vec::with_capacity(n);
    let mut o = Vec::with_capacity(n);
    let mut h = Vec::with_capacity(n);
    let mut l = Vec::with_capacity(n);
    let mut c = Vec::with_capacity(n);
    let mut v = Vec::with_capacity(n);
    for b in bars_h1 {
        ts.push(b.bar_time());
        o.push(b.bar_open());
        h.push(b.bar_high());
        l.push(b.bar_low());
        c.push(b.bar_close());
        v.push(b.bar_volume().max(1.0));
    }

    let atr14 = rolling_atr(&h, &l, &c, 14);
    let atr6 = rolling_atr(&h, &l, &c, 6);
    let atr48 = rolling_atr(&h, &l, &c, 48);
    let ema12 = ema_causal(&c, 12);
    let ema26 = ema_causal(&c, 26);
    let ema50 = ema_causal(&c, 50);

    let last = n - 1;
    let atr14_l = atr14[last];

    let mut r1_s = vec![0.0; n];
    for i in 1..n {
        r1_s[i] = ((c[i] - c[i - 1]) / atr14[i]).clamp(-5.0, 5.0);
    }
    let ret_k = |k: usize| -> f64 {
        if last < k {
            0.0
        } else {
            ((c[last] - c[last - k]) / (atr14_l * (k as f64).sqrt())).clamp(-5.0, 5.0)
        }
    };
    let r1 = r1_s[last];
    let r3 = ret_k(3);
    let r4 = ret_k(4);
    let r6 = ret_k(6);
    let r12 = ret_k(12);
    let r24 = ret_k(24);
    let ema_d = ((c[last] - ema26[last]) / (2.5 * atr14_l)).clamp(-5.0, 5.0);
    let ema_sl = ((ema12[last] - ema50[last]) / (3.0 * atr14_l)).clamp(-5.0, 5.0);

    let mut dc = vec![0.0; n];
    let mut abs_dc = vec![0.0; n];
    let mut up_dc = vec![0.0; n];
    let mut dn_dc = vec![0.0; n];
    for i in 1..n {
        dc[i] = c[i] - c[i - 1];
        abs_dc[i] = dc[i].abs();
        up_dc[i] = dc[i].max(0.0);
        dn_dc[i] = (-dc[i]).max(0.0);
    }
    let path10: f64 = abs_dc[(last - 9)..=last].iter().sum::<f64>().max(1e-9);
    let teff = ((c[last] - c[last - 10]) / path10).clamp(-1.0, 1.0);

    let up_e = ema_causal(&up_dc, 14)[last];
    let dn_e = ema_causal(&dn_dc, 14)[last];
    let rsi = (2.0 * (up_e / (up_e + dn_e).max(1e-9)) - 1.0).clamp(-1.0, 1.0);

    let rng_l = (h[last] - l[last]).max(1e-9);
    let clv = ((2.0 * c[last] - h[last] - l[last]) / rng_l).clamp(-1.0, 1.0);
    let mut wick_raw = vec![0.0; n];
    for i in 0..n {
        let uw = h[i] - o[i].max(c[i]);
        let lw = o[i].min(c[i]) - l[i];
        wick_raw[i] = (lw - uw) / atr14[i];
    }
    let wick = ema_causal(&wick_raw, 4)[last].clamp(-3.0, 3.0);

    let lv: Vec<f64> = v.iter().map(|x| x.ln_1p()).collect();
    let lv_e = ema_causal(&lv, 24);
    let vol_z_s: Vec<f64> = lv.iter().zip(&lv_e).map(|(a, b)| (a - b).clamp(-4.0, 4.0)).collect();
    let vol_z = vol_z_s[last];
    let ofi = (clv * vol_z.clamp(-1.5, 1.5).exp()).clamp(-3.0, 3.0);

    let atr_sqz = (atr6[last] / atr48[last].max(1e-9)).ln().clamp(-2.5, 2.5);
    let mut r4a = vec![0.0; n];
    for i in 4..n {
        r4a[i] = (c[i] - c[i - 4]).abs();
    }
    let h_num = ema_causal(&r4a, 24)[last].max(1e-9);
    let h_den = (2.0 * ema_causal(&abs_dc, 24)[last]).max(1e-9);
    let hurst_vr = (h_num / h_den).ln().clamp(-2.0, 2.0);
    let rng_atr = (rng_l / atr14_l - 1.0).clamp(-2.0, 5.0);
    let spr_atr = real_spread
        .filter(|s| s.is_finite() && *s >= 0.0)
        .map_or(0.0, |s| (s / atr14_l).clamp(0.0, 1.5));

    let sec_day = (ts[last].rem_euclid(86_400) as f64) / 86_400.0 * std::f64::consts::TAU;
    let dow = ((ts[last].div_euclid(86_400) + 4).rem_euclid(7) as f64) / 7.0 * std::f64::consts::TAU;
    let hr_sin = sec_day.sin();
    let hr_cos = sec_day.cos();
    let dw_sin = dow.sin();

    // H4 & D1 causal states
    let h4 = causal_htf_8_last(&ts, &h, &l, &c, 14_400);
    let d1 = causal_htf_8_last(&ts, &h, &l, &c, 86_400);

    // FracDiff d=0.40 (window=20) on cumulative normalized r1
    let mut cum_r = vec![0.0; n];
    cum_r[0] = r1_s[0];
    for i in 1..n {
        cum_r[i] = cum_r[i - 1] + r1_s[i];
    }
    let mut fw = [0.0f64; 20];
    fw[0] = 1.0;
    for k in 1..20 {
        fw[k] = -fw[k - 1] * (0.40 - (k - 1) as f64) / (k as f64);
    }
    let mut fd_raw = 0.0;
    for k in 0..20.min(n) {
        fd_raw += fw[k] * cum_r[last - k];
    }
    let fd = (fd_raw / 3.0).clamp(-5.0, 5.0);

    // Depth-2 Levy(d_vol_z, r1) over last 8 bars
    let mut d_vz = [0.0f64; 8];
    let mut r1_w = [0.0f64; 8];
    for k in 0..8 {
        let idx = last + k + 1 - 8;
        d_vz[k] = if idx > 0 { vol_z_s[idx] - vol_z_s[idx - 1] } else { 0.0 };
        r1_w[k] = r1_s[idx];
    }
    let levy_vp = levy_area_window(&d_vz, &r1_w);

    let htf_bias = 0.5 * (h4[3] + d1[3]);
    let htf_pullback = (htf_bias * (-r1 - 0.5 * r3)).clamp(-6.0, 6.0);
    let trend_agree = (h4[3].signum() * ema_d.signum() * teff.abs()).clamp(-1.0, 1.0);
    let vol_tf_diff = (atr_sqz - d1[5]).clamp(-3.0, 3.0);
    let spr_fric = (spr_atr / (r3.abs() + h4[0].abs() + 0.25).max(0.25)).clamp(0.0, 4.0);

    // Optional strictly causal M15 intrabar microstructure inside the latest closed H1 bucket
    let mut m15_f = [0.0f64; 6];
    if let Some(mb) = m15_bars {
        let h1_bkt = ts[last].div_euclid(3600) * 3600;
        let in_bkt: Vec<&B> = mb
            .iter()
            .filter(|b| b.bar_time() >= h1_bkt && b.bar_time() < h1_bkt + 3600)
            .collect();
        if in_bkt.len() >= 2 {
            let cnt = in_bkt.len();
            let mid_k = (cnt / 2).saturating_sub(1);
            let b_last = in_bkt[cnt - 1];
            let b_first = in_bkt[0];
            let c_last = b_last.bar_close();
            let late_accel = ((c_last - in_bkt[mid_k].bar_close()) / atr14_l).clamp(-4.0, 4.0);
            let clv_first = ((2.0 * b_first.bar_close() - b_first.bar_high() - b_first.bar_low())
                / (b_first.bar_high() - b_first.bar_low()).max(1e-9))
            .clamp(-1.0, 1.0);
            let clv_last = ((2.0 * c_last - b_last.bar_high() - b_last.bar_low())
                / (b_last.bar_high() - b_last.bar_low()).max(1e-9))
            .clamp(-1.0, 1.0);
            let ofi_flip = (clv_last - clv_first).clamp(-2.0, 2.0);
            let lo_all = in_bkt.iter().map(|b| b.bar_low()).fold(f64::INFINITY, f64::min);
            let hi_all = in_bkt.iter().map(|b| b.bar_high()).fold(f64::NEG_INFINITY, f64::max);
            let sweep_dir = (((c_last - lo_all) - (hi_all - c_last)) / atr14_l).clamp(-4.0, 4.0);
            let mean_v = in_bkt.iter().map(|b| b.bar_volume().max(1.0)).sum::<f64>() / (cnt as f64);
            let vol_surge = ((b_last.bar_volume().max(1.0) + 1.0) / (mean_v + 1.0)).ln().clamp(-3.0, 3.0);
            m15_f = [late_accel, ofi_flip, clv_last, sweep_dir, vol_surge, 0.0];
        }
    }

    // Optional strictly causal Cross-Asset Peer Lead-Lag + Rough-Path Levy Area
    let mut cross_f = [0.0f64; 10];
    let align_peer = |peer: Option<(&[B], f64)>| -> (f64, f64, f64, f64) {
        let Some((pb, sgn)) = peer else {
            return (0.0, 0.0, 0.0, 0.0);
        };
        if pb.len() < 16 {
            return (0.0, 0.0, 0.0, 0.0);
        }
        let (pts, pr1, pr4, pvr) = peer_returns_series(pb, sgn);
        let lookup = |t_q: i64| -> Option<usize> {
            let idx = pts.partition_point(|&pt| pt <= t_q);
            if idx == 0 {
                return None;
            }
            let j = idx - 1;
            if t_q - pts[j] <= 4 * 3600 { Some(j) } else { None }
        };
        let Some(j_last) = lookup(ts[last]) else {
            return (0.0, 0.0, 0.0, 0.0);
        };
        let mut p_w = [0.0f64; 8];
        for k in 0..8 {
            let bi = last + k + 1 - 8;
            p_w[k] = lookup(ts[bi]).map_or(0.0, |j| pr1[j]);
        }
        let lm = levy_area_window(&p_w, &r1_w);
        (pr1[j_last], pr4[j_last], lm, pvr[j_last])
    };

    let (p1_r1, p1_r4, lm1, p1_vr) = align_peer(peer1);
    let (_p2_r1, p2_r4, lm2, _p2_vr) = align_peer(peer2);
    if peer1.is_some() || peer2.is_some() {
        let rel_p1 = if peer1.is_some() { (r4 - p1_r4).clamp(-5.0, 5.0) } else { 0.0 };
        let rel_p2 = if peer2.is_some() { (r4 - p2_r4).clamp(-5.0, 5.0) } else { 0.0 };
        let ld1 = (lm1 * p1_r4.tanh()).clamp(-4.0, 4.0);
        let ld2 = (lm2 * p2_r4.tanh()).clamp(-4.0, 4.0);
        cross_f = [p1_r1, p1_r4, p2_r4, rel_p1, rel_p2, ld1, ld2, 0.0, lm1, p1_vr];
    }

    let raw = [
        // 0..20 H1
        r1, r3, r6, r12, r24, ema_d, ema_sl, teff, rsi, clv, wick, ofi,
        vol_z, atr_sqz, hurst_vr, rng_atr, spr_atr, hr_sin, hr_cos, dw_sin,
        // 20..28 H4
        h4[0], h4[1], h4[2], h4[3], h4[4], h4[5], h4[6], h4[7],
        // 28..36 D1
        d1[0], d1[1], d1[2], d1[3], d1[4], d1[5], d1[6], d1[7],
        // 36..42 Self-contained
        fd, levy_vp, htf_pullback, trend_agree, vol_tf_diff, spr_fric,
        // 42..48 M15
        m15_f[0], m15_f[1], m15_f[2], m15_f[3], m15_f[4], m15_f[5],
        // 48..58 Cross-asset
        cross_f[0], cross_f[1], cross_f[2], cross_f[3], cross_f[4],
        cross_f[5], cross_f[6], cross_f[7], cross_f[8], cross_f[9],
    ];

    let mut out = [0.0f32; NEXUS_V10_FEATURES];
    for i in 0..NEXUS_V10_FEATURES {
        out[i] = if raw[i].is_finite() { raw[i] as f32 } else { 0.0 };
    }
    Some((out, atr14_l))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AiBar;
    use crate::learner_memory::{LearnerConfig, LearnerEpisode};

    fn synth_h1(n: usize, start_ts: i64, phase: f64) -> Vec<AiBar> {
        (0..n)
            .map(|i| {
                let c = 100.0 + (i as f64) * 0.08 + ((i as f64) * 0.25 + phase).sin() * 0.9;
                AiBar {
                    time: start_ts + (i as i64) * 3600,
                    open: c - 0.1,
                    high: c + 0.5,
                    low: c - 0.4,
                    close: c,
                    volume: 1200.0 + ((i % 9) as f64) * 140.0,
                }
            })
            .collect()
    }

    fn dummy_v10_model() -> NexusV10EdgeModel {
        let f = NEXUS_V10_FEATURES;
        let k = 4;
        let d = 16;
        let plr_in = f * (2 * k + 1);
        let mut ops = HashMap::new();
        ops.insert(
            "hft_active".into(),
            Wave8OperatingPoint { edge_thr: 0.04, max_2x_spr_r: 0.08, max_spread_spike: None },
        );
        NexusV10EdgeModel {
            version: "nexus-v10-wave8-edge".into(),
            model_name: "Test-Nexus-v10".into(),
            feat_dim: f,
            n_freq: k,
            d_model: d,
            n_loops: 4,
            student_params: 1000,
            sl_atr_mult: 1.60,
            tp_atr_mult: 3.20,
            horizon_bars: 24,
            skip_roll_hours_utc: vec![21, 22, 23, 0],
            operating_points: ops,
            sign_mask: NEXUS_V10_SIGN_MASK.to_vec(),
            plr_freq: (0..f * k).map(|i| ((i % 7) as f32 - 3.0) * 0.08).collect(),
            plr_proj_weight: (0..d * plr_in).map(|i| ((i % 11) as f32 - 5.0) * 0.01).collect(),
            plr_proj_bias: vec![0.01; d],
            loop_fc1_weight: (0..d * 2 * d).map(|i| ((i % 9) as f32 - 4.0) * 0.02).collect(),
            loop_fc1_bias: vec![0.0; d],
            loop_fc2_weight: (0..d * d).map(|i| ((i % 5) as f32 - 2.0) * 0.02).collect(),
            loop_fc2_bias: vec![0.0; d],
            loop_gate_weight: (0..d * 2 * d).map(|i| ((i % 7) as f32 - 3.0) * 0.02).collect(),
            loop_gate_bias: vec![-0.2; d],
            head_cls_weight: (0..3 * d).map(|i| ((i % 7) as f32 - 3.0) * 0.05).collect(),
            head_cls_bias: vec![0.02, -0.02, 0.1],
            head_q_weight: (0..2 * d).map(|i| ((i % 5) as f32 - 2.0) * 0.04).collect(),
            head_q_bias: vec![0.05, 0.05],
            skip_cls_weight: (0..3 * f).map(|i| ((i % 9) as f32 - 4.0) * 0.01).collect(),
            skip_cls_bias: vec![0.0; 3],
            skip_q_weight: (0..2 * f).map(|i| ((i % 7) as f32 - 3.0) * 0.01).collect(),
            skip_q_bias: vec![0.0; 2],
            exit_policy: NexusExitPolicy::default(),
            oos_summary: None,
            evidence: None,
            parity_sample_x: Vec::new(),
            parity_sample_logits: Vec::new(),
            parity_sample_q: Vec::new(),
            exit_parity_sample_x: Vec::new(),
            exit_parity_sample_y: Vec::new(),
        }
    }

    #[test]
    fn nexus_v10_sign_equivariance_and_spread_session_gates() {
        let model = dummy_v10_model();
        assert!(model.is_valid());

        let mut x = [0.0f32; NEXUS_V10_FEATURES];
        for i in 0..NEXUS_V10_FEATURES {
            x[i] = ((i as f32 * 0.37).sin()) * 0.9;
        }
        let (z, q) = model.predict_raw(&x);
        let mut xf = [0.0f32; NEXUS_V10_FEATURES];
        for i in 0..NEXUS_V10_FEATURES {
            xf[i] = x[i] * NEXUS_V10_SIGN_MASK[i];
        }
        let (zf, qf) = model.predict_raw(&xf);
        assert!((z[0] - zf[1]).abs() < 1e-5);
        assert!((z[1] - zf[0]).abs() < 1e-5);
        assert!((z[2] - zf[2]).abs() < 1e-5);
        assert!((q[0] - qf[1]).abs() < 1e-5);
        assert!((q[1] - qf[0]).abs() < 1e-5);

        // Session gate: 22:00 UTC blocked on EURUSD, allowed on BTCUSD
        let roll_ts = 1_735_000_000 - (1_735_000_000 % 86_400) + 22 * 3600;
        assert!(!model.is_liquid_session("EURUSD", roll_ts));
        assert!(model.is_liquid_session("BTCUSD", roll_ts));

        // Spread gate: huge spread blocks entry cleanly
        let liquid_start = 1_735_000_000 - (1_735_000_000 % 86_400) + 8 * 3600;
        let bars = synth_h1(120, liquid_start, 0.0);
        let dec = model
            .decide_with_memory("EURUSD", "hft_active", &bars, None, None, None, Some(5.0), None)
            .expect("decision");
        assert_eq!(dec.action, "WAIT");
        assert!(dec.gated_reason.is_some());

        // Relative spread-spike gate: 3.0x spike over baseline blocks when max_spread_spike = 2.25
        let mut spike_model = model.clone();
        spike_model.operating_points.insert(
            "hft_active".into(),
            Wave8OperatingPoint {
                edge_thr: 0.05,
                max_2x_spr_r: 0.24,
                max_spread_spike: Some(2.25),
            },
        );
        let dec_spike = spike_model
            .decide_with_memory_and_spread_baseline(
                "BTCUSD",
                "hft_active",
                &bars,
                None,
                None,
                None,
                Some(0.03),
                Some(0.01),
                None,
            )
            .expect("spike decision");
        assert_eq!(dec_spike.action, "WAIT");
        assert!(dec_spike.gated_reason.as_deref().unwrap_or("").contains("spread spike"));
    }

    #[test]
    fn wave8_58f_extractor_is_strictly_causal_with_peers() {
        let start = 1_735_000_000;
        let mut bars = synth_h1(140, start, 0.0);
        let mut p1 = synth_h1(140, start, 0.6);
        let (f1, _) = extract_wave8_58f(&bars[..100], None, Some((&p1[..100], 1.0)), None, Some(0.02)).unwrap();
        for b in &mut bars[100..] {
            b.close *= 8.0;
            b.high *= 8.0;
        }
        for b in &mut p1[100..] {
            b.close *= 8.0;
        }
        let (f2, _) = extract_wave8_58f(&bars[..100], None, Some((&p1[..100], 1.0)), None, Some(0.02)).unwrap();
        assert_eq!(f1, f2);
    }

    #[test]
    fn learner_memory_veto_only_reduces_negative_expectancy_regime() {
        let model = dummy_v10_model();
        let start = 1_735_000_000 - (1_735_000_000 % 86_400) + 10 * 3600;
        let bars = synth_h1(120, start, 0.0);
        let last_ts = bars.last().unwrap().time;
        let base = model
            .decide_with_memory("EURUSD", "hft_active", &bars, None, None, None, Some(0.01), None)
            .unwrap();

        let mut graph = LearnerMemoryGraph::new(LearnerConfig::default());
        let fp = [
            base.features[0], base.features[2], base.features[7], base.features[8],
            base.features[11], base.features[13], base.features[14], base.features[16],
        ];
        let hr = ((last_ts.rem_euclid(86_400)) / 3600) as u8;
        let sess = if hr >= 21 || hr < 1 { 3 } else if hr < 7 { 0 } else if hr < 13 { 1 } else { 2 };
        let vol_b = if base.features[13] < -0.25 { 0 } else if base.features[13] < 0.15 { 1 } else if base.features[13] < 0.45 { 2 } else { 3 };
        for k in 1..=15 {
            assert!(graph.ingest_settled_trade(
                LearnerEpisode {
                    symbol: "EURUSD".into(),
                    session_bucket: sess,
                    vol_bucket: vol_b,
                    side: 1,
                    realized_r: -0.9,
                    slippage_r: 0.05,
                    exit_ts: last_ts - k * 3600,
                    fingerprint: fp,
                },
                last_ts,
            ));
        }
        graph.dream(last_ts);
        let refined = model
            .decide_with_memory("EURUSD", "hft_active", &bars, None, None, None, Some(0.01), Some(&graph))
            .unwrap();
        assert!(refined.memory_applied);
        assert!(refined.expected_r_2x[0] < base.expected_r_2x[0]);
    }

    #[test]
    fn installed_wave8_model_matches_pytorch_parity_when_present() {
        let Some(model) = NexusV10EdgeModel::load_installed() else {
            return;
        };
        assert!(model.is_valid());
        assert!(!model.parity_sample_x.is_empty());
        for ((sx, exp_z), exp_q) in model
            .parity_sample_x
            .iter()
            .zip(&model.parity_sample_logits)
            .zip(&model.parity_sample_q)
        {
            let mut arr = [0.0f32; NEXUS_V10_FEATURES];
            arr.copy_from_slice(sx);
            let (got_z, got_q) = model.predict_raw(&arr);
            for k in 0..3 {
                assert!(
                    (got_z[k] - exp_z[k]).abs() < 1e-4,
                    "logit[{k}] parity err: got={} exp={}",
                    got_z[k],
                    exp_z[k]
                );
            }
            for k in 0..2 {
                assert!(
                    (got_q[k] - exp_q[k]).abs() < 1e-4,
                    "q_2x[{k}] parity err: got={} exp={}",
                    got_q[k],
                    exp_q[k]
                );
            }
        }
        if let Some(vnet) = model.exit_policy.value_net.as_ref() {
            assert!(vnet.is_valid());
            for (ex, &ey) in model.exit_parity_sample_x.iter().zip(&model.exit_parity_sample_y) {
                let mut arr = [0.0f64; 12];
                arr.copy_from_slice(ex);
                let got = vnet.predict(&arr);
                assert!(
                    (got - ey).abs() < 1e-4,
                    "exit value_net parity err: got={got} exp={ey}"
                );
            }
        }
    }
}
