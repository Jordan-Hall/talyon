//! Talyon Nexus v5 Inference Kernel: NVIDIA Dory 2.0 + DeepSeek Engram + LightSeek TokenSpeed.
//!
//! Pure-Rust, WASM-compatible, zero-dependency neural inference engine designed for
//! low-latency trading models across Desktop, Mobile (Android/iOS), Hub, and WASM:
//!
//! 1. **DeepSeek Engram Conditional Memory (`arXiv:2601.07372`)**:
//!    - Multi-head hashed discrete regime/microstructure N-gram lookup tables (`O(1)` array
//!      indexing) modulated by context-aware RMSNorm gating.
//!    - **Temporal Engram (v5)**: Sequential 2-bar & 3-bar discrete candle-motif N-grams
//!      (`(tok[t-2], tok[t-1], tok[t])`) for `O(1)` recall of price-action sequences.
//! 2. **NVIDIA Dory 2.0 (`arXiv:2502.10297` + `arXiv:2610.12582`)**:
//!    - **Temporal Gated DeltaProduct (GDP) Encoder (v5)**: Exact `O(1)` rank-`n_h` Householder
//!      matrix state-space recurrence rolled over the last `W` closed bars (sign-equivariant).
//!    - **Elastic Latent Recurrence (ELR)**: Shared looped refinement block (`K = 1..4`)
//!      with input reinjection, loop-index conditioning, Squared-ReLU MLP, and
//!      Adaptive-Delta Gated Seams, trained with Depth Distillation.
//! 3. **LightSeek TokenSpeed Control Plane**:
//!    Strictly typed finite-state-machine router (`FastPath(K=1)` -> optional
//!    `DeepRefine(K=2..4)` -> `VolSpreadGate` -> `Decision`) with exact Bid/Ask
//!    Sign-Equivariance, post-hoc Temperature Calibration, and native multi-seed
//!    bagged ensemble execution (`extra_members`).

use crate::{AiBar, OhlcvBar};
use serde::{Deserialize, Serialize};

/// Number of dimensionless per-bar sequence features fed to `TemporalGdpEncoder`.
pub const SEQ_BAR_FEATURES: usize = 6;

/// Exact Bid/Ask sign-equivariance mask for the 6 per-bar sequence features:
/// `[ret1, body, close_pos, wick_bal, log_range, log_vol]`.
pub const SEQ_BAR_SIGN_MASK: [f64; SEQ_BAR_FEATURES] = [-1.0, -1.0, -1.0, -1.0, 1.0, 1.0];

/// Control-plane FSM terminal state (LightSeek TokenSpeed pattern).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlState {
    /// Early-exited at K=1 loop (clearly flat / low conviction; saves ~75% loop FLOPs).
    FastExitK1,
    /// Escalated to full K=max_loops latent refinement before final readout.
    DeepRefined,
    /// Blocked by the volatility-to-spread execution guard.
    VolSpreadBlocked,
}

/// Complete output of one Nexus v4/v5 forward pass.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NexusOutput {
    /// `[p_buy, p_sell, p_flat]`.
    pub probs: [f64; 3],
    /// Predicted normalized volatility/range ratio (auxiliary verified edge).
    pub pred_vol: f64,
    /// Number of latent recurrence loops actually executed (`1..=max_loops`).
    pub loops_used: usize,
    /// Mean Engram memory gate activation in `[0, 1]`.
    pub engram_gate_mean: f64,
    /// TokenSpeed control-plane routing verdict.
    pub state: ControlState,
}

/// DeepSeek Engram conditional memory configuration & multi-head lookup tables.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngramMemory {
    /// Feature index tuples hashed by each head (e.g. 4 heads of 3..4 features).
    pub groups: Vec<Vec<usize>>,
    /// Deterministic prime hash seeds per head (must match Python trainer).
    pub seeds: Vec<u64>,
    /// Number of slots per hash head.
    pub table_size: usize,
    /// Embedding dimension (matches `d_model`).
    pub embed_dim: usize,
    /// Flattened tables: `num_heads * table_size * embed_dim`.
    pub tables: Vec<f64>,
    /// Context-aware gate bias per head (`num_heads`).
    pub gate_bias: Vec<f64>,
    /// Residual memory blend scale.
    #[serde(default = "default_one")]
    pub mem_scale: f64,
}

/// Sequential 2-bar & 3-bar DeepSeek Engram candle-motif memory (v5).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemporalEngram {
    /// Window lengths hashed per head (e.g. `[2, 3]` for 2-bar bigram and 3-bar trigram).
    pub ngram_lens: Vec<usize>,
    /// Deterministic prime hash seeds per head.
    pub seeds: Vec<u64>,
    /// Number of slots per head.
    pub table_size: usize,
    /// Embedding dimension (matches `d_model`).
    pub embed_dim: usize,
    /// Flattened tables: `num_heads * table_size * embed_dim`.
    pub tables: Vec<f64>,
    /// Context-aware gate bias per head (`num_heads`).
    pub gate_bias: Vec<f64>,
    #[serde(default = "default_one")]
    pub mem_scale: f64,
}

/// Compact Dory 2.0 Temporal Gated DeltaProduct (GDP) bar-sequence encoder (v5).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemporalGdpEncoder {
    /// Number of per-bar input features (`SEQ_BAR_FEATURES = 6`).
    pub seq_feat_dim: usize,
    pub n_heads: usize,
    pub d_head: usize,
    /// Number of Householder reflections per step (`n_h`, typically 2).
    pub n_householder: usize,
    /// Hidden projection `dim = n_heads * d_head`.
    pub w_in: Vec<f64>,
    pub b_in: Vec<f64>,
    /// Decay gate: `n_heads * dim` + `n_heads`.
    pub w_g: Vec<f64>,
    pub b_g: Vec<f64>,
    /// Keys: `n_householder * dim * dim`.
    pub w_k: Vec<f64>,
    /// Values: `n_householder * dim * dim`.
    pub w_v: Vec<f64>,
    /// Householder step sizes beta: `n_householder * n_heads * dim` + `n_householder * n_heads`.
    pub w_b: Vec<f64>,
    pub b_b: Vec<f64>,
    /// Query and output gate: `dim * dim` each.
    pub w_q: Vec<f64>,
    pub w_o: Vec<f64>,
    /// Output projection `d_model * dim` (projects GDP readout into `NexusKernel::d_model`).
    pub w_out: Vec<f64>,
    /// Residual blend scale into `h0`.
    #[serde(default = "default_seq_scale")]
    pub seq_scale: f64,
}

fn default_one() -> f64 {
    1.0
}

fn default_seq_scale() -> f64 {
    0.5
}

fn default_max_loops() -> usize {
    4
}

fn default_elastic_prob() -> f64 {
    0.34
}

/// Orthogonal Chebyshev-Polynomial KAN (`ChebyKAN`) edge layer (Nexus v6).
///
/// Maps `u = tanh(0.5 * x)` through `T_2(u) = 2u^2 - 1` (even) and `T_3(u) = 4u^3 - 3u` (odd)
/// into `d_model`, breaking MLP spectral bias on sharp financial saturation & U-shaped regimes
/// while preserving exact Bid/Ask Sign-Equivariance.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChebyKanLayer {
    pub feat_dim: usize,
    pub d_model: usize,
    /// `d_model * feat_dim` weights for `T_2(u)`.
    pub w_t2: Vec<f64>,
    /// `d_model * feat_dim` weights for `T_3(u)`.
    pub w_t3: Vec<f64>,
    #[serde(default = "default_kan_scale")]
    pub scale: f64,
}

fn default_kan_scale() -> f64 {
    0.5
}

/// One CatBoost-style symmetric (oblivious) decision tree of depth `D <= 6`.
/// Evaluates completely branchlessly in `D` comparisons -> 1 bitmask lookup (`< 15 ns`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObliviousTree {
    /// Feature indices split at each level (`len == depth`).
    pub features: Vec<usize>,
    /// Split thresholds at each level (`len == depth`).
    pub thresholds: Vec<f64>,
    /// Flattened `(2^depth) * 3` leaf logits `[buy, sell, flat]`.
    pub leaf_logits: Vec<f64>,
}

/// Pure-Rust branchless Oblivious Gradient-Boosted Decision Forest (`ObliviousGbdt`).
/// Fused inside the sign-equivariant Nexus v6 head for sharp non-smooth regime splits.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObliviousGbdt {
    pub feat_dim: usize,
    pub depth: usize,
    pub trees: Vec<ObliviousTree>,
    #[serde(default = "default_one")]
    pub weight: f64,
    #[serde(default)]
    pub bias: [f64; 3],
}

/// Titans-inspired Test-Time Surprise Fast-Weight Online Memory (`O(1)` per bar).
///
/// Updates a small `3 x feat_dim` associative fast-weight matrix ONLY after a trade or
/// horizon outcome is realized (strictly causal, zero lookahead) using a surprise-gated
/// delta rule so the model adapts smoothly to live regime drift without offline retraining.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TitansOnlineMemory {
    pub feat_dim: usize,
    /// Exponential forgetting factor in `(0.90, 0.999)`.
    pub decay: f64,
    /// Fast-weight step size `eta` in `(0.005, 0.15)`.
    pub lr: f64,
    /// Maximum absolute logit correction applied at inference (`<= 0.5`).
    pub max_logit_shift: f64,
    /// Flattened `3 * feat_dim` fast-weight state.
    pub weights: Vec<f64>,
    pub updates: u64,
}

/// Complete serializable Nexus v4/v5/v6 (`Dory 2.0 + Engram + ChebyKAN + ObliviousGBDT + TokenSpeed`) kernel weights.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexusKernel {
    pub feat_dim: usize,
    pub d_model: usize,
    pub ffn_dim: usize,
    #[serde(default = "default_max_loops")]
    pub max_loops: usize,
    /// Exact Bid/Ask sign-equivariance mask (`-1.0` = signed, `+1.0` = unsigned).
    /// When empty, symmetry wrapper is bypassed.
    #[serde(default)]
    pub sign_mask: Vec<f64>,
    /// TokenSpeed K=1 early-exit directional probability threshold.
    #[serde(default = "default_elastic_prob")]
    pub elastic_min_prob: f64,
    /// Optional volatility-to-spread execution gate (`0.0` = disabled).
    #[serde(default)]
    pub max_spread_to_vol: f64,
    /// Post-hoc NLL temperature scaling divisor (`1.0` = unscaled).
    #[serde(default = "default_one")]
    pub temperature: f64,
    /// When `true`, `pred_vol` represents `log1p(fwd_range / scale)` so expected
    /// forward range in scale units is `pred_vol.exp_m1()`.
    #[serde(default)]
    pub vol_in_log1p_scale: bool,

    // 1. Input Block: feat_dim -> d_model + LayerNorm + SiLU
    pub w_in: Vec<f64>,
    pub b_in: Vec<f64>,
    pub ln_in_g: Vec<f64>,
    pub ln_in_b: Vec<f64>,

    // 2. DeepSeek Engram Conditional Memory (static cross-TF + optional temporal N-gram)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engram: Option<EngramMemory>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temporal_engram: Option<TemporalEngram>,

    /// Optional Dory 2.0 Temporal Gated DeltaProduct (GDP) bar-sequence encoder (v5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temporal_gdp: Option<TemporalGdpEncoder>,

    /// Optional Chebyshev-Polynomial KAN edge basis layer (v6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cheby_kan: Option<ChebyKanLayer>,

    /// Optional pure-Rust branchless Oblivious GBDT residual forest (v6 hybrid fusion).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gbdt: Option<ObliviousGbdt>,

    // 3. Dory 2.0 Shared Elastic Latent Recurrence (ELR) Block
    /// Loop-index embeddings: `max_loops * d_model`.
    pub loop_emb: Vec<f64>,
    /// Input reinjection projection: `d_model * d_model`.
    pub w_reinject: Vec<f64>,
    pub ln_loop_g: Vec<f64>,
    pub ln_loop_b: Vec<f64>,
    /// Squared-ReLU MLP: `ffn_dim * d_model` and `d_model * ffn_dim`.
    pub w_ff1: Vec<f64>,
    pub b_ff1: Vec<f64>,
    pub w_ff2: Vec<f64>,
    pub b_ff2: Vec<f64>,
    /// Adaptive-Delta Gated Seam: `d_model * (2 * d_model)` + `d_model`.
    pub w_seam: Vec<f64>,
    pub b_seam: Vec<f64>,

    // 4. Output Block + Low-Capacity Residual Linear Skip
    pub ln_out_g: Vec<f64>,
    pub ln_out_b: Vec<f64>,
    /// `3 * d_model` + `3`.
    pub w_out: Vec<f64>,
    pub b_out: Vec<f64>,
    /// Residual linear skip (`3 * feat_dim` + `3`).
    #[serde(default)]
    pub w_skip: Vec<f64>,
    #[serde(default)]
    pub b_skip: Vec<f64>,
    /// Auxiliary volatility forecast head (`d_model` + `1` + optional `feat_dim` skip).
    #[serde(default)]
    pub w_vol: Vec<f64>,
    #[serde(default)]
    pub b_vol: f64,
    #[serde(default)]
    pub w_vol_skip: Vec<f64>,

    /// Optional extra bagged ensemble members (same feature schema; averaged with `self`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_members: Vec<NexusKernel>,
}

// ------------------------------------------------------------------ math primitives

#[inline]
fn sigmoid(x: f64) -> f64 {
    if x >= 0.0 {
        1.0 / (1.0 + (-x).exp())
    } else {
        let e = x.exp();
        e / (1.0 + e)
    }
}

#[inline]
fn silu(x: f64) -> f64 {
    x * sigmoid(x)
}

#[inline]
fn softplus(x: f64) -> f64 {
    if x > 20.0 { x } else { (1.0 + x.exp()).ln() }
}

#[inline]
fn softmax3(z: [f64; 3]) -> [f64; 3] {
    let m = z[0].max(z[1]).max(z[2]);
    let e0 = (z[0] - m).exp();
    let e1 = (z[1] - m).exp();
    let e2 = (z[2] - m).exp();
    let s = (e0 + e1 + e2).max(1e-12);
    [e0 / s, e1 / s, e2 / s]
}

fn layer_norm(x: &[f64], g: &[f64], b: &[f64], out: &mut [f64]) {
    let n = x.len();
    if n == 0 {
        return;
    }
    let mean = x.iter().sum::<f64>() / n as f64;
    let var = x.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / n as f64;
    let inv = 1.0 / (var + 1e-5).sqrt();
    for i in 0..n {
        out[i] = (x[i] - mean) * inv * g[i] + b[i];
    }
}

fn rms_norm_into(x: &[f64], out: &mut [f64]) {
    let n = x.len();
    if n == 0 {
        return;
    }
    let ms = x.iter().map(|v| v * v).sum::<f64>() / n as f64;
    let inv = 1.0 / (ms + 1e-6).sqrt();
    for i in 0..n {
        out[i] = x[i] * inv;
    }
}

/// Canonical sign-equivariant 5-level quantizer: `v -> bin in 0..=4`.
/// Exact symmetry: `quantize(-v) == 4 - quantize(v)` for all finite `v != 0`.
#[inline]
pub fn engram_quantize_bin(v: f64) -> u64 {
    if v < -1.0 {
        0
    } else if v < -0.35 {
        1
    } else if v <= 0.35 {
        2
    } else if v <= 1.0 {
        3
    } else {
        4
    }
}

/// Deterministic cross-language (Rust & Python bit-exact) multi-head hash.
#[inline]
pub fn engram_hash(tokens: &[u64], seed: u64, table_size: usize) -> usize {
    let mut h: u64 = seed ^ 0x9E37_79B9_7F4A_7C15;
    for &t in tokens {
        h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9).wrapping_add(t + 1);
        h ^= h >> 30;
    }
    (h as usize) % table_size.max(1)
}

impl EngramMemory {
    pub fn is_valid(&self, d_model: usize) -> bool {
        let heads = self.groups.len();
        heads > 0
            && self.seeds.len() == heads
            && self.gate_bias.len() == heads
            && self.table_size > 0
            && self.embed_dim == d_model
            && self.tables.len() == heads * self.table_size * d_model
    }

    /// Retrieve and context-gate conditional memory into `mem_out` (returns mean gate).
    pub fn lookup(&self, x_norm: &[f64], h_in: &[f64], mem_out: &mut [f64]) -> f64 {
        let d = self.embed_dim;
        for v in mem_out.iter_mut() {
            *v = 0.0;
        }
        if !self.is_valid(d) || h_in.len() != d || mem_out.len() != d {
            return 0.0;
        }
        let mut h_rms = vec![0.0; d];
        let mut e_rms = vec![0.0; d];
        rms_norm_into(h_in, &mut h_rms);
        let inv_sqrt_d = 1.0 / (d as f64).sqrt();
        let mut gate_sum = 0.0;
        let mut toks = [0u64; 8];

        for (head, grp) in self.groups.iter().enumerate() {
            let k = grp.len().min(toks.len());
            for (ti, &fi) in grp.iter().take(k).enumerate() {
                let v = x_norm.get(fi).copied().unwrap_or(0.0);
                toks[ti] = engram_quantize_bin(v);
            }
            let slot = engram_hash(&toks[..k], self.seeds[head], self.table_size);
            let base = (head * self.table_size + slot) * d;
            rms_norm_into(&self.tables[base..base + d], &mut e_rms);

            let mut dot = 0.0;
            for j in 0..d {
                dot += h_rms[j] * e_rms[j];
            }
            let g = sigmoid(dot * inv_sqrt_d + self.gate_bias[head]);
            gate_sum += g;
            for j in 0..d {
                mem_out[j] += g * e_rms[j];
            }
        }
        let scale = self.mem_scale / (self.groups.len() as f64);
        for v in mem_out.iter_mut() {
            *v *= scale;
        }
        gate_sum / (self.groups.len() as f64)
    }
}

/// Canonical sign-equivariant candle-motif token (`0..125`) from a 6-feature sequence bar.
/// Exact symmetry: flipping signed features (`ret1, body`) maps `b0 -> 4-b0`, `b1 -> 4-b1`,
/// keeping `b2` (unsigned `log_range`) invariant.
#[inline]
pub fn bar_motif_token(bar_feat: &[f64; SEQ_BAR_FEATURES]) -> u64 {
    let b0 = engram_quantize_bin(bar_feat[0]); // ret1
    let b1 = engram_quantize_bin(bar_feat[1] * 2.0); // body in [-1,1] -> [-2,2]
    let b2 = engram_quantize_bin(bar_feat[4]); // centered log_range
    (b0 * 5 + b1) * 5 + b2
}

/// Extract the last `max_len` strictly causal normalized decision-timeframe bars
/// `[ret1, body, close_pos, wick_bal, log_range, log_vol]` for `TemporalGdpEncoder`
/// and `TemporalEngram`. Zero CME/COMEX data required (works on standard broker OHLCV).
pub fn extract_bar_sequence<B: OhlcvBar>(
    bars: &[B],
    decision_tf_min: u32,
    max_len: usize,
) -> Vec<[f64; SEQ_BAR_FEATURES]> {
    if bars.len() < 3 || max_len == 0 {
        return Vec::new();
    }
    // Resample to decision_tf_min buckets when bars are finer than decision_tf_min
    let step_sec = (decision_tf_min as i64) * 60;
    let mut src: Vec<AiBar> = Vec::new();
    let dt_sample = (bars[bars.len() - 1].bar_time() - bars[bars.len() - 2].bar_time()).abs();
    if step_sec > 0 && dt_sample > 0 && dt_sample < step_sec {
        for b in bars {
            let bkt = b.bar_time().div_euclid(step_sec) * step_sec;
            if let Some(last) = src.last_mut() {
                if last.time == bkt {
                    if b.bar_high() > last.high {
                        last.high = b.bar_high();
                    }
                    if b.bar_low() < last.low {
                        last.low = b.bar_low();
                    }
                    last.close = b.bar_close();
                    last.volume += b.bar_volume().max(0.0);
                    continue;
                }
            }
            src.push(AiBar {
                time: bkt,
                open: b.bar_open(),
                high: b.bar_high(),
                low: b.bar_low(),
                close: b.bar_close(),
                volume: b.bar_volume().max(0.0),
            });
        }
    } else {
        src.reserve(bars.len());
        for b in bars {
            src.push(AiBar {
                time: b.bar_time(),
                open: b.bar_open(),
                high: b.bar_high(),
                low: b.bar_low(),
                close: b.bar_close(),
                volume: b.bar_volume().max(0.0),
            });
        }
    }

    let n = src.len();
    if n < 3 {
        return Vec::new();
    }
    let start = n.saturating_sub(max_len);
    let mut seq = Vec::with_capacity(n - start);
    let ln2 = core::f64::consts::LN_2;

    for i in start..n {
        let w_lo = i.saturating_sub(19);
        let cnt = (i - w_lo + 1) as f64;
        let mut rng_sum = 0.0;
        let mut vol_sum = 0.0;
        for k in w_lo..=i {
            rng_sum += (src[k].high - src[k].low).max(1e-9);
            vol_sum += src[k].volume.max(1.0);
        }
        let scale = (rng_sum / cnt).max(1e-9);
        let med_vol = (vol_sum / cnt).max(1.0);

        let b = &src[i];
        let prev_c = if i > 0 { src[i - 1].close } else { b.open };
        let rng = (b.high - b.low).max(1e-9);
        let ret1 = ((b.close - prev_c) / scale).clamp(-6.0, 6.0);
        let body = ((b.close - b.open) / rng).clamp(-1.0, 1.0);
        let close_pos = ((b.close - b.low) / rng - 0.5).clamp(-0.5, 0.5);
        let uw = b.high - b.open.max(b.close);
        let lw = b.open.min(b.close) - b.low;
        let wick_bal = ((lw - uw) / rng).clamp(-1.0, 1.0);
        let log_range = ((1.0 + rng / scale).ln() - ln2).clamp(-1.0, 3.0);
        let log_vol = ((1.0 + b.volume.max(1.0) / med_vol).ln() - ln2).clamp(-1.0, 3.0);
        seq.push([ret1, body, close_pos, wick_bal, log_range, log_vol]);
    }
    seq
}

impl TemporalEngram {
    pub fn is_valid(&self, d_model: usize) -> bool {
        let heads = self.ngram_lens.len();
        heads > 0
            && self.seeds.len() == heads
            && self.gate_bias.len() == heads
            && self.table_size > 0
            && self.embed_dim == d_model
            && self.tables.len() == heads * self.table_size * d_model
    }

    pub fn lookup(
        &self,
        seq: &[[f64; SEQ_BAR_FEATURES]],
        h_in: &[f64],
        mem_out: &mut [f64],
    ) -> f64 {
        let d = self.embed_dim;
        for v in mem_out.iter_mut() {
            *v = 0.0;
        }
        if !self.is_valid(d) || seq.is_empty() || h_in.len() != d || mem_out.len() != d {
            return 0.0;
        }
        let mut h_rms = vec![0.0; d];
        let mut e_rms = vec![0.0; d];
        rms_norm_into(h_in, &mut h_rms);
        let inv_sqrt_d = 1.0 / (d as f64).sqrt();
        let mut gate_sum = 0.0;
        let mut toks = [0u64; 8];
        let n = seq.len();

        for (head, &ng_len) in self.ngram_lens.iter().enumerate() {
            let k = ng_len.clamp(1, toks.len()).min(n);
            let offset = n - k;
            for ti in 0..k {
                toks[ti] = bar_motif_token(&seq[offset + ti]);
            }
            let slot = engram_hash(&toks[..k], self.seeds[head], self.table_size);
            let base = (head * self.table_size + slot) * d;
            rms_norm_into(&self.tables[base..base + d], &mut e_rms);

            let mut dot = 0.0;
            for j in 0..d {
                dot += h_rms[j] * e_rms[j];
            }
            let g = sigmoid(dot * inv_sqrt_d + self.gate_bias[head]);
            gate_sum += g;
            for j in 0..d {
                mem_out[j] += g * e_rms[j];
            }
        }
        let scale = self.mem_scale / (self.ngram_lens.len() as f64);
        for v in mem_out.iter_mut() {
            *v *= scale;
        }
        gate_sum / (self.ngram_lens.len() as f64)
    }
}

impl TemporalGdpEncoder {
    pub fn is_valid(&self, d_model: usize) -> bool {
        let dim = self.n_heads * self.d_head;
        let nh = self.n_householder;
        self.seq_feat_dim == SEQ_BAR_FEATURES
            && self.n_heads > 0
            && self.d_head > 0
            && self.d_head <= 32
            && nh >= 1
            && nh <= 4
            && self.w_in.len() == dim * self.seq_feat_dim
            && self.b_in.len() == dim
            && self.w_g.len() == self.n_heads * dim
            && self.b_g.len() == self.n_heads
            && self.w_k.len() == nh * dim * dim
            && self.w_v.len() == nh * dim * dim
            && self.w_b.len() == nh * self.n_heads * dim
            && self.b_b.len() == nh * self.n_heads
            && self.w_q.len() == dim * dim
            && self.w_o.len() == dim * dim
            && self.w_out.len() == d_model * dim
    }

    pub fn param_count(&self) -> usize {
        self.w_in.len()
            + self.b_in.len()
            + self.w_g.len()
            + self.b_g.len()
            + self.w_k.len()
            + self.w_v.len()
            + self.w_b.len()
            + self.b_b.len()
            + self.w_q.len()
            + self.w_o.len()
            + self.w_out.len()
    }

    /// Roll Dory 2.0 Gated DeltaProduct across `seq` and add residual projection into `h_out`.
    pub fn encode_into(&self, seq: &[[f64; SEQ_BAR_FEATURES]], h_out: &mut [f64]) {
        let d_model = h_out.len();
        if !self.is_valid(d_model) || seq.is_empty() {
            return;
        }
        let dim = self.n_heads * self.d_head;
        let nh = self.n_householder;
        let mut gdp = GatedDeltaProductState::new(self.n_heads, self.d_head);
        let mut u = vec![0.0; dim];
        let mut decay = vec![0.0; self.n_heads];
        let mut keys_buf = vec![vec![0.0; dim]; nh];
        let mut vals_buf = vec![vec![0.0; dim]; nh];
        let mut betas_buf = vec![vec![0.0; self.n_heads]; nh];
        let mut query = vec![0.0; dim];
        let mut out_gate = vec![0.0; dim];
        let mut y = vec![0.0; dim];

        for bar in seq {
            for i in 0..dim {
                let mut s = self.b_in[i];
                let row = i * SEQ_BAR_FEATURES;
                for j in 0..SEQ_BAR_FEATURES {
                    s += self.w_in[row + j] * bar[j];
                }
                u[i] = silu(s);
            }
            for h in 0..self.n_heads {
                let mut s = self.b_g[h];
                let row = h * dim;
                for j in 0..dim {
                    s += self.w_g[row + j] * u[j];
                }
                decay[h] = sigmoid(s);
            }
            for br in 0..nh {
                let kv_base = br * dim * dim;
                for i in 0..dim {
                    let mut sk = 0.0;
                    let mut sv = 0.0;
                    let row = kv_base + i * dim;
                    for j in 0..dim {
                        sk += self.w_k[row + j] * u[j];
                        sv += self.w_v[row + j] * u[j];
                    }
                    keys_buf[br][i] = sk;
                    vals_buf[br][i] = sv;
                }
                let b_w_base = br * self.n_heads * dim;
                let b_b_base = br * self.n_heads;
                for h in 0..self.n_heads {
                    let mut sb = self.b_b[b_b_base + h];
                    let row = b_w_base + h * dim;
                    for j in 0..dim {
                        sb += self.w_b[row + j] * u[j];
                    }
                    betas_buf[br][h] = 1.95 * sigmoid(sb);
                }
            }
            for i in 0..dim {
                let mut sq = 0.0;
                let mut so = 0.0;
                let row = i * dim;
                for j in 0..dim {
                    sq += self.w_q[row + j] * u[j];
                    so += self.w_o[row + j] * u[j];
                }
                query[i] = sq;
                out_gate[i] = so;
            }
            let k_refs: Vec<&[f64]> = keys_buf.iter().map(|v| v.as_slice()).collect();
            let v_refs: Vec<&[f64]> = vals_buf.iter().map(|v| v.as_slice()).collect();
            let b_refs: Vec<&[f64]> = betas_buf.iter().map(|v| v.as_slice()).collect();
            gdp.step(&decay, &k_refs, &v_refs, &b_refs, &query, &out_gate, &mut y);
        }

        for i in 0..d_model {
            let mut s = 0.0;
            let row = i * dim;
            for j in 0..dim {
                s += self.w_out[row + j] * y[j];
            }
            h_out[i] += self.seq_scale * s;
        }
    }
}

impl ChebyKanLayer {
    pub fn is_valid(&self, feat_dim: usize, d_model: usize) -> bool {
        self.feat_dim == feat_dim
            && self.d_model == d_model
            && self.w_t2.len() == d_model * feat_dim
            && self.w_t3.len() == d_model * feat_dim
    }

    pub fn param_count(&self) -> usize {
        self.w_t2.len() + self.w_t3.len()
    }

    pub fn add_into(&self, x: &[f64], out: &mut [f64]) {
        let f = self.feat_dim;
        let d = self.d_model;
        if !self.is_valid(f, d) || x.len() != f || out.len() != d {
            return;
        }
        let mut t2 = vec![0.0; f];
        let mut t3 = vec![0.0; f];
        for j in 0..f {
            let u = (0.5 * x[j]).tanh();
            let u2 = u * u;
            t2[j] = 2.0 * u2 - 1.0;
            t3[j] = u * (4.0 * u2 - 3.0);
        }
        let sc = self.scale;
        for i in 0..d {
            let mut s = 0.0;
            let row = i * f;
            for j in 0..f {
                s += self.w_t2[row + j] * t2[j] + self.w_t3[row + j] * t3[j];
            }
            out[i] += sc * s;
        }
    }
}

impl ObliviousGbdt {
    pub fn is_valid(&self, feat_dim: usize) -> bool {
        if self.feat_dim != feat_dim || self.depth == 0 || self.depth > 6 || self.trees.is_empty() {
            return false;
        }
        let leaves = 1usize << self.depth;
        self.trees.iter().all(|t| {
            t.features.len() == self.depth
                && t.thresholds.len() == self.depth
                && t.leaf_logits.len() == leaves * 3
                && t.features.iter().all(|&fi| fi < feat_dim)
        })
    }

    pub fn param_count(&self) -> usize {
        self.trees
            .iter()
            .map(|t| t.features.len() + t.thresholds.len() + t.leaf_logits.len())
            .sum::<usize>()
            + 4
    }

    /// Branchless oblivious-tree forest evaluation (`< 15 ns` per tree in `--release`).
    #[inline]
    pub fn predict_logits(&self, x: &[f64]) -> [f64; 3] {
        let mut z = self.bias;
        let d = self.depth;
        for tree in &self.trees {
            let mut idx = 0usize;
            for lv in 0..d {
                let fi = tree.features[lv];
                idx = (idx << 1) | usize::from(x[fi] > tree.thresholds[lv]);
            }
            let base = idx * 3;
            z[0] += tree.leaf_logits[base];
            z[1] += tree.leaf_logits[base + 1];
            z[2] += tree.leaf_logits[base + 2];
        }
        [z[0] * self.weight, z[1] * self.weight, z[2] * self.weight]
    }
}

impl TitansOnlineMemory {
    pub fn new(feat_dim: usize) -> Self {
        Self {
            feat_dim,
            decay: 0.985,
            lr: 0.03,
            max_logit_shift: 0.35,
            weights: vec![0.0; 3 * feat_dim],
            updates: 0,
        }
    }

    /// Read bounded adaptive logit correction `[dz_buy, dz_sell, dz_flat]` for normalized features.
    pub fn predict_shift(&self, x_norm: &[f64]) -> [f64; 3] {
        if x_norm.len() != self.feat_dim || self.weights.len() != 3 * self.feat_dim {
            return [0.0; 3];
        }
        let norm = x_norm.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-6);
        let lim = self.max_logit_shift.abs();
        let mut out = [0.0; 3];
        for c in 0..3 {
            let row = c * self.feat_dim;
            let mut dot = 0.0;
            for j in 0..self.feat_dim {
                dot += self.weights[row + j] * (x_norm[j] / norm);
            }
            out[c] = dot.clamp(-lim, lim);
        }
        out
    }

    /// Strictly causal surprise-gated delta update called ONLY after outcome is realized.
    /// `realized_class`: `0 = buy won`, `1 = sell won`, `2 = flat/scratch`.
    pub fn observe_realized(
        &mut self,
        x_norm: &[f64],
        predicted_probs: [f64; 3],
        realized_class: usize,
    ) {
        if x_norm.len() != self.feat_dim
            || self.weights.len() != 3 * self.feat_dim
            || realized_class >= 3
        {
            return;
        }
        // Surprise = 1 - p(realized_class), high when regime shifted unexpectedly
        let surprise = (1.0 - predicted_probs[realized_class].clamp(0.01, 0.99)).clamp(0.0, 1.0);
        let norm = x_norm.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-6);
        let pred_shift = self.predict_shift(x_norm);
        let dec = self.decay.clamp(0.85, 0.9995);
        let step = self.lr * surprise;
        for c in 0..3 {
            let target = if c == realized_class { 1.0 } else { -0.5 };
            let err = target - pred_shift[c];
            let row = c * self.feat_dim;
            for j in 0..self.feat_dim {
                let k_j = x_norm[j] / norm;
                self.weights[row + j] =
                    (self.weights[row + j] * dec + step * err * k_j).clamp(-2.0, 2.0);
            }
        }
        self.updates += 1;
    }
}

/// Exact Rough-Path Depth-2 Lévy Area Lead-Lag statistic between two increment streams.
///
/// Computes `A(X, Y) = 0.5 * sum_t (X_{t-1} * dY_t - Y_{t-1} * dX_t)` normalized by
/// `sqrt(sum(dX^2) * sum(dY^2))`. Positive => `X` led `Y` within the window;
/// Negative => `Y` led `X`. Parameter-free, scale-invariant, `< 200 ns` in Rust.
pub fn levy_area_lead_lag(dx: &[f64], dy: &[f64]) -> f64 {
    let n = dx.len().min(dy.len());
    if n < 2 {
        return 0.0;
    }
    let mut cx = 0.0;
    let mut cy = 0.0;
    let mut area = 0.0;
    let mut ex = 0.0;
    let mut ey = 0.0;
    for t in 0..n {
        let ix = dx[t];
        let iy = dy[t];
        area += 0.5 * (cx * iy - cy * ix);
        cx += ix;
        cy += iy;
        ex += ix * ix;
        ey += iy * iy;
    }
    let denom = (ex * ey).sqrt().max(1e-9);
    (area / denom).clamp(-4.0, 4.0)
}

/// Fixed-window Fractional Differentiation (`FracDiff`, López de Prado) on a price/log-price series.
/// Preserves long-range trend memory (`d in (0, 1)`, default `0.40`) while achieving stationarity.
pub fn fractional_diff_last(series: &[f64], d: f64, window: usize) -> f64 {
    let n = series.len();
    if n < 2 || window < 2 {
        return 0.0;
    }
    let k_max = window.min(n);
    let mut w = 1.0;
    let mut sum = 0.0;
    for k in 0..k_max {
        sum += w * series[n - 1 - k];
        w = -w * (d - k as f64) / ((k + 1) as f64);
    }
    sum
}

impl NexusKernel {
    pub fn is_valid(&self) -> bool {
        let f = self.feat_dim;
        let d = self.d_model;
        let ff = self.ffn_dim;
        let k = self.max_loops;
        f > 0
            && d > 0
            && ff > 0
            && k >= 1
            && self.w_in.len() == d * f
            && self.b_in.len() == d
            && self.ln_in_g.len() == d
            && self.ln_in_b.len() == d
            && self.loop_emb.len() == k * d
            && self.w_reinject.len() == d * d
            && self.ln_loop_g.len() == d
            && self.ln_loop_b.len() == d
            && self.w_ff1.len() == ff * d
            && self.b_ff1.len() == ff
            && self.w_ff2.len() == d * ff
            && self.b_ff2.len() == d
            && self.w_seam.len() == d * (2 * d)
            && self.b_seam.len() == d
            && self.ln_out_g.len() == d
            && self.ln_out_b.len() == d
            && self.w_out.len() == 3 * d
            && self.b_out.len() == 3
            && self.engram.as_ref().map_or(true, |e| e.is_valid(d))
            && self
                .temporal_engram
                .as_ref()
                .map_or(true, |e| e.is_valid(d))
            && self.temporal_gdp.as_ref().map_or(true, |g| g.is_valid(d))
            && self.cheby_kan.as_ref().map_or(true, |c| c.is_valid(f, d))
            && self.gbdt.as_ref().map_or(true, |g| g.is_valid(f))
            && self
                .extra_members
                .iter()
                .all(|m| m.feat_dim == f && m.is_valid())
    }

    pub fn param_count(&self) -> usize {
        let engram_p = self
            .engram
            .as_ref()
            .map_or(0, |e| e.tables.len() + e.gate_bias.len());
        let teng_p = self
            .temporal_engram
            .as_ref()
            .map_or(0, |e| e.tables.len() + e.gate_bias.len());
        let tgdp_p = self.temporal_gdp.as_ref().map_or(0, |g| g.param_count());
        let kan_p = self.cheby_kan.as_ref().map_or(0, |c| c.param_count());
        let gbdt_p = self.gbdt.as_ref().map_or(0, |g| g.param_count());
        let extra_p: usize = self.extra_members.iter().map(|m| m.param_count()).sum();
        self.w_in.len()
            + self.b_in.len()
            + self.ln_in_g.len()
            + self.ln_in_b.len()
            + engram_p
            + teng_p
            + tgdp_p
            + kan_p
            + gbdt_p
            + self.loop_emb.len()
            + self.w_reinject.len()
            + self.ln_loop_g.len()
            + self.ln_loop_b.len()
            + self.w_ff1.len()
            + self.b_ff1.len()
            + self.w_ff2.len()
            + self.b_ff2.len()
            + self.w_seam.len()
            + self.b_seam.len()
            + self.ln_out_g.len()
            + self.ln_out_b.len()
            + self.w_out.len()
            + self.b_out.len()
            + self.w_skip.len()
            + self.b_skip.len()
            + self.w_vol.len()
            + self.w_vol_skip.len()
            + 1
            + extra_p
    }

    fn encode_base(&self, x: &[f64], seq: Option<&[[f64; SEQ_BAR_FEATURES]]>) -> (Vec<f64>, f64) {
        let f = self.feat_dim;
        let d = self.d_model;
        let mut pre = vec![0.0; d];
        for i in 0..d {
            let mut s = self.b_in[i];
            let row = i * f;
            for j in 0..f {
                s += self.w_in[row + j] * x[j];
            }
            pre[i] = s;
        }
        if let Some(kan) = &self.cheby_kan {
            kan.add_into(x, &mut pre);
        }
        let mut h = vec![0.0; d];
        layer_norm(&pre, &self.ln_in_g, &self.ln_in_b, &mut h);
        for v in &mut h {
            *v = silu(*v);
        }
        let mut gate_sum = 0.0;
        let mut gate_cnt = 0usize;
        if let Some(engram) = &self.engram {
            let mut mem = vec![0.0; d];
            gate_sum += engram.lookup(x, &h, &mut mem);
            gate_cnt += 1;
            for i in 0..d {
                h[i] += mem[i];
            }
        }
        if let Some(s) = seq.filter(|s| !s.is_empty()) {
            if let Some(teng) = &self.temporal_engram {
                let mut mem = vec![0.0; d];
                gate_sum += teng.lookup(s, &h, &mut mem);
                gate_cnt += 1;
                for i in 0..d {
                    h[i] += mem[i];
                }
            }
            if let Some(tgdp) = &self.temporal_gdp {
                tgdp.encode_into(s, &mut h);
            }
        }
        let gate_mean = if gate_cnt > 0 {
            gate_sum / gate_cnt as f64
        } else {
            0.0
        };
        (h, gate_mean)
    }

    fn step_loop(&self, h: &[f64], h0: &[f64], k: usize) -> Vec<f64> {
        let d = self.d_model;
        let ff = self.ffn_dim;
        // Input reinjection + loop conditioning
        let mut pre = vec![0.0; d];
        let emb_base = k * d;
        for i in 0..d {
            let mut r = 0.0;
            let row = i * d;
            for j in 0..d {
                r += self.w_reinject[row + j] * h0[j];
            }
            pre[i] = h[i] + r + self.loop_emb[emb_base + i];
        }
        let mut u = vec![0.0; d];
        layer_norm(&pre, &self.ln_loop_g, &self.ln_loop_b, &mut u);

        // Dory 2.0 Squared-ReLU MLP
        let mut hid = vec![0.0; ff];
        for i in 0..ff {
            let mut s = self.b_ff1[i];
            let row = i * d;
            for j in 0..d {
                s += self.w_ff1[row + j] * u[j];
            }
            let r = s.max(0.0);
            hid[i] = r * r;
        }
        let mut delta = vec![0.0; d];
        for i in 0..d {
            let mut s = self.b_ff2[i];
            let row = i * ff;
            for j in 0..ff {
                s += self.w_ff2[row + j] * hid[j];
            }
            delta[i] = s;
        }

        // Dory 2.0 Adaptive-Delta Gated Seam
        let mut next = vec![0.0; d];
        let two_d = 2 * d;
        for i in 0..d {
            let mut s = self.b_seam[i];
            let row = i * two_d;
            for j in 0..d {
                s += self.w_seam[row + j] * h[j];
                s += self.w_seam[row + d + j] * h0[j];
            }
            let alpha = sigmoid(s);
            next[i] = h[i] + alpha * delta[i];
        }
        next
    }

    fn readout(&self, h: &[f64], x: &[f64]) -> ([f64; 3], f64) {
        let d = self.d_model;
        let f = self.feat_dim;
        let mut hn = vec![0.0; d];
        layer_norm(h, &self.ln_out_g, &self.ln_out_b, &mut hn);

        let mut z = [0.0; 3];
        let has_skip = self.w_skip.len() == 3 * f && self.b_skip.len() == 3;
        for c in 0..3 {
            let mut s = self.b_out[c];
            let row = c * d;
            for j in 0..d {
                s += self.w_out[row + j] * hn[j];
            }
            if has_skip {
                s += self.b_skip[c];
                let srow = c * f;
                for j in 0..f {
                    s += self.w_skip[srow + j] * x[j];
                }
            }
            z[c] = s;
        }
        if let Some(gbdt) = &self.gbdt {
            let gz = gbdt.predict_logits(x);
            z[0] += gz[0];
            z[1] += gz[1];
            z[2] += gz[2];
        }

        let mut v_raw = self.b_vol;
        if self.w_vol.len() == d {
            for j in 0..d {
                v_raw += self.w_vol[j] * hn[j];
            }
        }
        if self.w_vol_skip.len() == f {
            for j in 0..f {
                v_raw += self.w_vol_skip[j] * x[j];
            }
        }
        let pred_vol = if !self.w_vol.is_empty() || !self.w_vol_skip.is_empty() {
            softplus(v_raw)
        } else {
            0.0
        };
        (z, pred_vol)
    }

    /// Run TokenSpeed elastic inference (`K=1` fast path -> optional `K=max_loops` deep path)
    /// with exact Bid/Ask Sign-Equivariance when `sign_mask` is set.
    ///
    /// `spread_in_scale` is optional `current_spread / bar_scale` for the Vol-Spread Gate.
    pub fn predict_elastic(&self, x_norm: &[f64], spread_in_scale: Option<f64>) -> NexusOutput {
        self.predict_elastic_with_seq(x_norm, None, spread_in_scale)
    }

    /// Run TokenSpeed elastic inference with optional recent bar sequence for v5
    /// `TemporalGdpEncoder` + `TemporalEngram` and native multi-seed ensemble averaging.
    pub fn predict_elastic_with_seq(
        &self,
        x_norm: &[f64],
        seq: Option<&[[f64; SEQ_BAR_FEATURES]]>,
        spread_in_scale: Option<f64>,
    ) -> NexusOutput {
        if !self.is_valid() || x_norm.len() != self.feat_dim {
            return NexusOutput {
                probs: [1.0 / 3.0; 3],
                pred_vol: 0.0,
                loops_used: 0,
                engram_gate_mean: 0.0,
                state: ControlState::FastExitK1,
            };
        }

        let mut out = self.predict_single(x_norm, seq);
        if !self.extra_members.is_empty() {
            let n = (1 + self.extra_members.len()) as f64;
            let mut p_sum = out.probs;
            let mut v_sum = out.pred_vol;
            let mut g_sum = out.engram_gate_mean;
            let mut max_loops = out.loops_used;
            let mut any_deep = out.state == ControlState::DeepRefined;
            for m in &self.extra_members {
                let mo = m.predict_single(x_norm, seq);
                for c in 0..3 {
                    p_sum[c] += mo.probs[c];
                }
                v_sum += mo.pred_vol;
                g_sum += mo.engram_gate_mean;
                max_loops = max_loops.max(mo.loops_used);
                any_deep |= mo.state == ControlState::DeepRefined;
            }
            out.probs = [p_sum[0] / n, p_sum[1] / n, p_sum[2] / n];
            out.pred_vol = v_sum / n;
            out.engram_gate_mean = g_sum / n;
            out.loops_used = max_loops;
            out.state = if any_deep {
                ControlState::DeepRefined
            } else {
                ControlState::FastExitK1
            };
        }

        // Volatility-to-Spread Execution Gate (monetizing our verified high-R^2 vol edge)
        if self.max_spread_to_vol > 0.0 && out.pred_vol > 1e-6 {
            if let Some(spr) = spread_in_scale {
                let expected_range = if self.vol_in_log1p_scale {
                    out.pred_vol.exp_m1().max(1e-6)
                } else {
                    out.pred_vol
                };
                if spr.is_finite() && spr / expected_range > self.max_spread_to_vol {
                    out.probs = [0.15, 0.15, 0.70];
                    out.state = ControlState::VolSpreadBlocked;
                }
            }
        }
        out
    }

    fn predict_single(
        &self,
        x_norm: &[f64],
        seq: Option<&[[f64; SEQ_BAR_FEATURES]]>,
    ) -> NexusOutput {
        let use_sym = self.sign_mask.len() == self.feat_dim;
        let x_flip: Vec<f64> = if use_sym {
            x_norm
                .iter()
                .zip(&self.sign_mask)
                .map(|(&v, &m)| v * m)
                .collect()
        } else {
            Vec::new()
        };
        let seq_flip: Option<Vec<[f64; SEQ_BAR_FEATURES]>> = if use_sym {
            seq.map(|s| {
                s.iter()
                    .map(|bar| {
                        let mut f = [0.0; SEQ_BAR_FEATURES];
                        for j in 0..SEQ_BAR_FEATURES {
                            f[j] = bar[j] * SEQ_BAR_SIGN_MASK[j];
                        }
                        f
                    })
                    .collect()
            })
        } else {
            None
        };

        let inv_t = 1.0 / self.temperature.max(0.05);
        let scale_t = |z: [f64; 3]| [z[0] * inv_t, z[1] * inv_t, z[2] * inv_t];

        let (h0_p, g_p) = self.encode_base(x_norm, seq);
        let h1_p = self.step_loop(&h0_p, &h0_p, 0);
        let (z1_p, v1_p) = self.readout(&h1_p, x_norm);

        let (h0_n, h1_n, z1, v1, g_mean) = if use_sym {
            let (h0n, g_n) = self.encode_base(&x_flip, seq_flip.as_deref());
            let h1n = self.step_loop(&h0n, &h0n, 0);
            let (z1n, v1n) = self.readout(&h1n, &x_flip);
            let z_eq = [
                0.5 * (z1_p[0] + z1n[1]),
                0.5 * (z1_p[1] + z1n[0]),
                0.5 * (z1_p[2] + z1n[2]),
            ];
            (h0n, h1n, z_eq, 0.5 * (v1_p + v1n), 0.5 * (g_p + g_n))
        } else {
            (Vec::new(), Vec::new(), z1_p, v1_p, g_p)
        };

        let p1 = softmax3(scale_t(z1));
        let dir_top1 = p1[0].max(p1[1]);

        // TokenSpeed Control Plane: early-exit at K=1 when clearly flat!
        let (probs, pred_vol, loops_used, state) =
            if self.max_loops <= 1 || dir_top1 < self.elastic_min_prob {
                (p1, v1, 1, ControlState::FastExitK1)
            } else {
                let mut hp = h1_p;
                for k in 1..self.max_loops {
                    hp = self.step_loop(&hp, &h0_p, k);
                }
                let (zk_p, vk_p) = self.readout(&hp, x_norm);
                let (zk, vk) = if use_sym {
                    let mut hn = h1_n;
                    for k in 1..self.max_loops {
                        hn = self.step_loop(&hn, &h0_n, k);
                    }
                    let (zk_n, vk_n) = self.readout(&hn, &x_flip);
                    (
                        [
                            0.5 * (zk_p[0] + zk_n[1]),
                            0.5 * (zk_p[1] + zk_n[0]),
                            0.5 * (zk_p[2] + zk_n[2]),
                        ],
                        0.5 * (vk_p + vk_n),
                    )
                } else {
                    (zk_p, vk_p)
                };
                (
                    softmax3(scale_t(zk)),
                    vk,
                    self.max_loops,
                    ControlState::DeepRefined,
                )
            };

        NexusOutput {
            probs,
            pred_vol,
            loops_used,
            engram_gate_mean: g_mean,
            state,
        }
    }
}

// ------------------------------------------------------------------ Streaming Gated DeltaProduct (GDP)

/// Fixed-size `O(1)` streaming Gated DeltaProduct (GDP) state-space matrix (`arXiv:2502.10297`).
///
/// Maintains `n_heads` associative memory matrices of shape `(d_head x d_head)` updated via
/// scalar forget gate `g` and `n_householder` L2-normalized Householder delta updates.
/// Zero allocation on `step()`, guaranteed spectral norm <= 1 over unbounded tick streams.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GatedDeltaProductState {
    pub n_heads: usize,
    pub d_head: usize,
    /// Flattened `(n_heads, d_head, d_head)` associative matrix state.
    pub state: Vec<f64>,
}

impl GatedDeltaProductState {
    pub fn new(n_heads: usize, d_head: usize) -> Self {
        Self {
            n_heads,
            d_head,
            state: vec![0.0; n_heads * d_head * d_head],
        }
    }

    pub fn reset(&mut self) {
        for v in &mut self.state {
            *v = 0.0;
        }
    }

    /// Apply one exact Gated DeltaProduct tick step (`n_h` Householder updates) and query readout.
    ///
    /// - `decay`: per-head scalar forget gate in `(0, 1)` (`len == n_heads`)
    /// - `keys`: slice of `n_h` vectors, each `n_heads * d_head` (L2-normalized internally)
    /// - `vals`: slice of `n_h` vectors, each `n_heads * d_head`
    /// - `betas`: slice of `n_h` slices, each `n_heads` in `(0, 1.95]`
    /// - `query`: `n_heads * d_head`
    /// - `out_gate`: `n_heads * d_head` (SiLU-activated output gate)
    /// - `out`: destination slice `n_heads * d_head`
    pub fn step(
        &mut self,
        decay: &[f64],
        keys: &[&[f64]],
        vals: &[&[f64]],
        betas: &[&[f64]],
        query: &[f64],
        out_gate: &[f64],
        out: &mut [f64],
    ) {
        let h_n = self.n_heads;
        let dh = self.d_head;
        let mat = dh * dh;
        let mut sk = [0.0f64; 32];
        let mut kn = [0.0f64; 32];
        debug_assert!(dh <= 32);

        for h in 0..h_n {
            let g = decay[h].clamp(0.0, 1.0);
            let s_base = h * mat;
            for idx in 0..mat {
                self.state[s_base + idx] *= g;
            }
            let v_off = h * dh;
            for branch in 0..keys.len() {
                let k_slice = &keys[branch][v_off..v_off + dh];
                let v_slice = &vals[branch][v_off..v_off + dh];
                let beta = betas[branch][h].clamp(0.0, 1.98);
                let norm = k_slice.iter().map(|c| c * c).sum::<f64>().sqrt().max(1e-8);
                for j in 0..dh {
                    kn[j] = k_slice[j] / norm;
                }
                for i in 0..dh {
                    let mut dot = 0.0;
                    let row = s_base + i * dh;
                    for j in 0..dh {
                        dot += self.state[row + j] * kn[j];
                    }
                    sk[i] = dot;
                }
                for i in 0..dh {
                    let delta = beta * (v_slice[i] - sk[i]);
                    let row = s_base + i * dh;
                    for j in 0..dh {
                        self.state[row + j] += delta * kn[j];
                    }
                }
            }
            // Query readout: y = SiLU(o) * (S @ q_hat)
            let q_slice = &query[v_off..v_off + dh];
            let q_norm = q_slice.iter().map(|c| c * c).sum::<f64>().sqrt().max(1e-8);
            for i in 0..dh {
                let mut dot = 0.0;
                let row = s_base + i * dh;
                for j in 0..dh {
                    dot += self.state[row + j] * (q_slice[j] / q_norm);
                }
                out[v_off + i] = silu(out_gate[v_off + i]) * dot;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_kernel() -> NexusKernel {
        let f = 6;
        let d = 4;
        let ff = 8;
        let k = 4;
        let table_size = 16;
        let engram = EngramMemory {
            groups: vec![vec![0, 1, 2], vec![3, 4, 5]],
            seeds: vec![131, 257],
            table_size,
            embed_dim: d,
            tables: (0..2 * table_size * d)
                .map(|i| ((i % 7) as f64 - 3.0) * 0.05)
                .collect(),
            gate_bias: vec![0.0, 0.0],
            mem_scale: 1.0,
        };
        let temporal_engram = TemporalEngram {
            ngram_lens: vec![2, 3],
            seeds: vec![313, 617],
            table_size,
            embed_dim: d,
            tables: (0..2 * table_size * d)
                .map(|i| ((i % 5) as f64 - 2.0) * 0.04)
                .collect(),
            gate_bias: vec![-0.2, -0.2],
            mem_scale: 0.8,
        };
        let n_heads = 2;
        let d_head = 2;
        let dim = n_heads * d_head;
        let nh = 2;
        let temporal_gdp = TemporalGdpEncoder {
            seq_feat_dim: SEQ_BAR_FEATURES,
            n_heads,
            d_head,
            n_householder: nh,
            w_in: (0..dim * SEQ_BAR_FEATURES)
                .map(|i| ((i % 5) as f64 - 2.0) * 0.08)
                .collect(),
            b_in: vec![0.0; dim],
            w_g: vec![0.05; n_heads * dim],
            b_g: vec![1.5; n_heads],
            w_k: (0..nh * dim * dim)
                .map(|i| ((i % 7) as f64 - 3.0) * 0.06)
                .collect(),
            w_v: (0..nh * dim * dim)
                .map(|i| ((i % 5) as f64 - 2.0) * 0.06)
                .collect(),
            w_b: vec![0.04; nh * n_heads * dim],
            b_b: vec![0.0; nh * n_heads],
            w_q: (0..dim * dim)
                .map(|i| ((i % 3) as f64 - 1.0) * 0.1)
                .collect(),
            w_o: vec![0.1; dim * dim],
            w_out: (0..d * dim)
                .map(|i| ((i % 5) as f64 - 2.0) * 0.07)
                .collect(),
            seq_scale: 0.5,
        };
        NexusKernel {
            feat_dim: f,
            d_model: d,
            ffn_dim: ff,
            max_loops: k,
            sign_mask: vec![-1.0, -1.0, 1.0, -1.0, 1.0, 1.0],
            elastic_min_prob: 0.34,
            max_spread_to_vol: 0.5,
            temperature: 1.0,
            vol_in_log1p_scale: true,
            w_in: (0..d * f).map(|i| ((i % 5) as f64 - 2.0) * 0.1).collect(),
            b_in: vec![0.01; d],
            ln_in_g: vec![1.0; d],
            ln_in_b: vec![0.0; d],
            engram: Some(engram),
            temporal_engram: Some(temporal_engram),
            temporal_gdp: Some(temporal_gdp),
            loop_emb: (0..k * d).map(|i| (i as f64) * 0.01).collect(),
            w_reinject: vec![0.05; d * d],
            ln_loop_g: vec![1.0; d],
            ln_loop_b: vec![0.0; d],
            w_ff1: (0..ff * d).map(|i| ((i % 9) as f64 - 4.0) * 0.05).collect(),
            b_ff1: vec![0.0; ff],
            w_ff2: (0..d * ff).map(|i| ((i % 7) as f64 - 3.0) * 0.05).collect(),
            b_ff2: vec![0.0; d],
            w_seam: vec![0.02; d * (2 * d)],
            b_seam: vec![-0.5; d],
            ln_out_g: vec![1.0; d],
            ln_out_b: vec![0.0; d],
            w_out: vec![
                0.1, -0.1, 0.05, 0.2, -0.1, 0.1, -0.05, -0.2, 0.0, 0.0, 0.0, 0.0,
            ],
            b_out: vec![0.2, -0.1, -0.1],
            w_skip: vec![
                0.6, 0.3, 0.0, 0.2, 0.0, 0.0, -0.6, -0.3, 0.0, -0.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
                0.0, 0.0,
            ],
            b_skip: vec![0.0, 0.0, 0.0],
            w_vol: vec![0.2; d],
            b_vol: 0.5,
            w_vol_skip: vec![0.0, 0.0, 0.3, 0.0, 0.2, 0.1],
            extra_members: Vec::new(),
            cheby_kan: None,
            gbdt: None,
        }
    }

    #[test]
    fn sign_equivariance_guarantees_exact_buy_sell_symmetry() {
        let k = sample_kernel();
        let x = [1.2, 0.8, 0.5, 0.9, 1.1, -0.2];
        let x_flip: Vec<f64> = x.iter().zip(&k.sign_mask).map(|(a, b)| a * b).collect();
        let seq = [
            [0.6, 0.5, 0.3, -0.2, 0.2, 0.1],
            [-0.4, -0.3, -0.2, 0.4, 0.5, -0.1],
            [1.1, 0.8, 0.4, 0.1, 0.9, 0.4],
        ];
        let seq_flip: Vec<[f64; SEQ_BAR_FEATURES]> = seq
            .iter()
            .map(|b| {
                let mut f = [0.0; SEQ_BAR_FEATURES];
                for j in 0..SEQ_BAR_FEATURES {
                    f[j] = b[j] * SEQ_BAR_SIGN_MASK[j];
                }
                f
            })
            .collect();
        let o1 = k.predict_elastic_with_seq(&x, Some(&seq), None);
        let o2 = k.predict_elastic_with_seq(&x_flip, Some(&seq_flip), None);
        assert!((o1.probs[0] - o2.probs[1]).abs() < 1e-10);
        assert!((o1.probs[1] - o2.probs[0]).abs() < 1e-10);
        assert!((o1.probs[2] - o2.probs[2]).abs() < 1e-10);
        assert!((o1.pred_vol - o2.pred_vol).abs() < 1e-10);
        assert_eq!(o1.loops_used, 4);
        assert_eq!(o1.state, ControlState::DeepRefined);
    }

    #[test]
    fn zero_signed_features_yield_zero_directional_bias() {
        let k = sample_kernel();
        let x_neutral = [0.0, 0.0, 2.5, 0.0, 3.0, -1.5];
        let seq_neutral = [[0.0, 0.0, 0.0, 0.0, 0.6, 0.2]; 4];
        let out = k.predict_elastic_with_seq(&x_neutral, Some(&seq_neutral), None);
        assert!((out.probs[0] - out.probs[1]).abs() < 1e-12);
    }

    #[test]
    fn tokenspeed_vol_spread_gate_blocks_high_spread_chop() {
        let k = sample_kernel();
        let x = [1.2, 0.8, 0.5, 0.9, 1.1, -0.2];
        let ok = k.predict_elastic(&x, Some(0.1));
        assert_eq!(ok.state, ControlState::DeepRefined);
        let blocked = k.predict_elastic(&x, Some(5.0));
        assert_eq!(blocked.state, ControlState::VolSpreadBlocked);
        assert!(blocked.probs[2] > 0.65);
    }

    #[test]
    fn ensemble_and_temperature_calibration_preserve_symmetry_and_valid_probs() {
        let mut m0 = sample_kernel();
        let mut m1 = sample_kernel();
        m1.temperature = 1.6;
        m0.extra_members.push(m1);
        assert!(m0.is_valid());
        assert!(m0.param_count() > sample_kernel().param_count());
        let x = [1.0, 0.5, 0.3, 0.7, 0.8, -0.1];
        let x_flip: Vec<f64> = x.iter().zip(&m0.sign_mask).map(|(a, b)| a * b).collect();
        let o1 = m0.predict_elastic(&x, None);
        let o2 = m0.predict_elastic(&x_flip, None);
        assert!(((o1.probs[0] + o1.probs[1] + o1.probs[2]) - 1.0).abs() < 1e-10);
        assert!((o1.probs[0] - o2.probs[1]).abs() < 1e-10);
    }

    #[test]
    fn gated_deltaproduct_streaming_state_remains_bounded() {
        let mut gdp = GatedDeltaProductState::new(2, 4);
        let decay = [0.92, 0.88];
        let k1 = [1.0, -0.5, 0.25, 0.75, -0.3, 0.8, 0.1, -0.6];
        let k2 = [-0.4, 0.9, -0.1, 0.2, 0.7, -0.2, 0.5, 0.3];
        let v1 = [0.5, 0.2, -0.3, 0.4, 0.1, -0.5, 0.6, 0.2];
        let v2 = [-0.2, 0.7, 0.1, -0.4, 0.3, 0.4, -0.2, 0.5];
        let b1 = [0.8, 1.2];
        let b2 = [1.4, 0.6];
        let q = [0.5, 0.5, -0.5, 0.5, 0.2, -0.4, 0.6, 0.1];
        let o = [0.8; 8];
        let mut out = [0.0; 8];
        for _ in 0..500 {
            gdp.step(
                &decay,
                &[&k1, &k2],
                &[&v1, &v2],
                &[&b1, &b2],
                &q,
                &o,
                &mut out,
            );
        }
        assert!(out.iter().all(|v| v.is_finite() && v.abs() < 10.0));
    }

    #[test]
    fn python_pytorch_parity_check_when_exported() {
        let candidates = [
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/models/markets"),
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build/nexus_models"),
        ];
        for base in candidates {
            let parity_path = base.join("_parity_check.json");
            let Ok(raw_p) = std::fs::read_to_string(&parity_path) else {
                continue;
            };
            let pv: serde_json::Value = serde_json::from_str(&raw_p).unwrap();
            let sym = pv["symbol"].as_str().unwrap();
            let raw_m = std::fs::read_to_string(base.join(format!("{sym}.json"))).unwrap();
            let mv: serde_json::Value = serde_json::from_str(&raw_m).unwrap();
            let kernel: NexusKernel = serde_json::from_value(mv["nexus"].clone()).unwrap();
            assert!(kernel.is_valid());

            let xs = pv["x_norm"].as_array().unwrap();
            let seqs = pv.get("seq").and_then(|v| v.as_array());
            let eps = pv["expected_probs"].as_array().unwrap();
            let evs = pv["expected_vol"].as_array().unwrap();
            for i in 0..xs.len() {
                let x: Vec<f64> = xs[i]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_f64().unwrap())
                    .collect();
                let seq_vec: Option<Vec<[f64; SEQ_BAR_FEATURES]>> = seqs.map(|arr| {
                    arr[i]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|bar| {
                            let b = bar.as_array().unwrap();
                            let mut row = [0.0; SEQ_BAR_FEATURES];
                            for j in 0..SEQ_BAR_FEATURES {
                                row[j] = b[j].as_f64().unwrap();
                            }
                            row
                        })
                        .collect()
                });
                let ep: Vec<f64> = eps[i]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_f64().unwrap())
                    .collect();
                let ev = evs[i].as_f64().unwrap();
                let out = kernel.predict_elastic_with_seq(&x, seq_vec.as_deref(), None);
                for c in 0..3 {
                    assert!(
                        (out.probs[c] - ep[c]).abs() < 5e-4,
                        "row {i} class {c}: rust={} py={}",
                        out.probs[c],
                        ep[c]
                    );
                }
                assert!(
                    (out.pred_vol - ev).abs() < 2e-3,
                    "row {i} vol: rust={} py={}",
                    out.pred_vol,
                    ev
                );
            }
        }
    }
}
