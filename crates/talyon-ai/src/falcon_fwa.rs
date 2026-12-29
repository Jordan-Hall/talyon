//! Pure-Rust `O(1)`-per-bar **Falcon-1 / Falcon-2 / Falcon-3 Fast Weight Attention (FWA)**
//! for continual intraday regime adaptation, implementing **arXiv:2608.27763**
//! (*"Fast Weight Attention for Continual Learning"*, Yifan Zhang et al., ByteDance Seed / Princeton).
//!
//! ### Exact Causal Read-After-Write Formulation
//! Using prefix-aligned next-latent pairs `x_t = phi(k_{t-1})`, `y_t = v_t` with boundary
//! `x_1 = 0, eta_1 = 0`, residual `r_t = y_t - S_{t-1}^T x_t`, and readout `o_t = S_t^T phi(q_t)`:
//!
//! 1. **Falcon-1 (scalar NLMS ridge update):**
//!    - `eta_t = beta_t / (||x_t||_2^2 + lambda_t + eps)`, `beta_t in (0, 2)`
//!    - `S_t = (1 - eta_t * lambda_t) * S_{t-1} + eta_t * x_t * r_t^T`
//! 2. **Falcon-2 (per-channel plasticity `beta_t in R^{d_v}` — fast/slow trading timescales):**
//!    - `eta_{j,t} = beta_{j,t} / (||x_t||_2^2 + lambda_t + eps)`
//!    - `S_t = S_{t-1} * (I - lambda_t * Diag(eta_t)) + x_t * (eta_t * r_t)^T`
//! 3. **Falcon-3 (bounded sliding-window rehearsal `I_t` of `B` recent causal pairs):**
//!    - `S_t = (1 - eta_t * lambda_t) * S_{t-1} + (eta_t / B_t) * sum_{j in I_t} x_j * (y_j - S_{t-1}^T x_j)^T`
//!    - `eta_t = beta_t / (mu_t^(B) + lambda_t + eps)` where `mu_t^(B)` is either the exact spectral
//!      norm `lambda_max(1/B_t * sum x_j x_j^T)` (via fast `B x B` Gram power iteration) or the `O(1)`
//!      trace upper bound `1/B_t * sum ||x_j||_2^2`.
//!
//! ### Trading Safety Properties
//! - **Exact BUY↔SELL Sign-Equivariance:** Odd feature maps (`PhiKind::Tanh` or `PhiKind::L2Norm`)
//!   guarantee `phi(-z) = -phi(z)`, so flipping `(q, k, v) -> (-q, -k, -v)` leaves `S_t` invariant
//!   and negates `o_t -> -o_t` with `0.0` directional bias.
//! - **Context-Bound Persistence (arXiv:2608.09867 hardening):** Optional [`FalconContextTag`]
//!   binds serialized fast-weight states to `(model_version, symbol, session_id)` to reject
//!   accidental cross-symbol or cross-model state replay.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Supported causal key/query feature maps `phi(z)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PhiKind {
    /// Odd bounded `tanh(z)`: guarantees exact BUY↔SELL sign-equivariance (`phi(-z) = -phi(z)`).
    Tanh,
    /// Odd L2-normalized `z / (||z||_2 + eps)`: unit-norm keys with exact sign-equivariance.
    L2Norm,
    /// Standard SiLU `z * sigmoid(z)` (use inside twin-averaged wrapper for exact symmetry).
    Silu,
}

/// Falcon update rule variant from arXiv:2608.27763.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FalconVariant {
    /// Scalar NLMS ridge update (`beta in (0, 2)`).
    Falcon1,
    /// Per-channel plasticity `beta_j in (0, 2)` enabling multi-timescale fast/slow channels.
    Falcon2,
    /// Sliding-window bounded rehearsal over the last `B` causal `(x_j, y_j)` pairs.
    Falcon3,
}

/// Spectral step-size bound mode for Falcon-3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MuBoundMode {
    /// Exact `lambda_max(1/B_t * sum x_j x_j^T)` via tiny `B x B` Gram power iteration.
    ExactGram,
    /// `O(1)` trace upper bound `1/B_t * sum ||x_j||_2^2` for ultra-low-latency edge inference.
    TraceUpperBound,
}

/// Context tag binding a serialized Falcon fast-weight matrix to a specific model, symbol, and session
/// so stale or foreign states cannot be silently replayed across incompatible contexts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FalconContextTag {
    pub model_version: String,
    pub symbol: String,
    pub session_id: String,
}

/// Configuration for a single-head pure-Rust Falcon Fast Weight Attention state cell.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FalconConfig {
    pub d_k: usize,
    pub d_v: usize,
    pub variant: FalconVariant,
    pub phi: PhiKind,
    /// Scalar base plasticity `beta in (0, 2)` (used by Falcon-1 & Falcon-3, and as default for Falcon-2).
    pub beta: f32,
    /// Optional per-channel plasticity `beta_j in (0, 2)` of length `d_v` (used by Falcon-2).
    #[serde(default)]
    pub beta_channels: Vec<f32>,
    /// Ridge regularization `lambda >= 0` (controls exponential forgetting / shrinkage).
    pub lambda: f32,
    /// Numerical stability floor `eps > 0`.
    pub eps: f32,
    /// Sliding rehearsal window size `B >= 1` for Falcon-3 (default `4`).
    pub rehearsal_window: usize,
    /// Spectral bound mode for Falcon-3.
    pub mu_mode: MuBoundMode,
}

impl FalconConfig {
    pub fn falcon2_multi_timescale(d_k: usize, d_v: usize) -> Self {
        // Log-spaced per-channel plasticities from slow regime memory (0.12) to fast shock adaptation (1.35)
        let mut beta_channels = Vec::with_capacity(d_v);
        for j in 0..d_v {
            let frac = if d_v <= 1 {
                0.5
            } else {
                (j as f32) / ((d_v - 1) as f32)
            };
            let b = 0.12f32 * (1.35f32 / 0.12f32).powf(frac);
            beta_channels.push(b.clamp(0.01, 1.95));
        }
        Self {
            d_k,
            d_v,
            variant: FalconVariant::Falcon2,
            phi: PhiKind::Tanh,
            beta: 0.65,
            beta_channels,
            lambda: 0.08,
            eps: 1e-5,
            rehearsal_window: 4,
            mu_mode: MuBoundMode::ExactGram,
        }
    }

    pub fn falcon3_rehearsal(d_k: usize, d_v: usize, window: usize) -> Self {
        Self {
            d_k,
            d_v,
            variant: FalconVariant::Falcon3,
            phi: PhiKind::Tanh,
            beta: 0.75,
            beta_channels: Vec::new(),
            lambda: 0.08,
            eps: 1e-5,
            rehearsal_window: window.max(1),
            mu_mode: MuBoundMode::ExactGram,
        }
    }
}

/// Streaming `O(1)`-per-bar Falcon Fast Weight Attention cell (`S_t in R^{d_k x d_v}`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FalconFwaState {
    pub cfg: FalconConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tag: Option<FalconContextTag>,
    /// Row-major `d_k x d_v` fast-weight matrix `S_t`.
    pub s_mat: Vec<f32>,
    /// Strictly causal previous key `k_{t-1}` (`None` at `t = 1` boundary so `x_1 = 0, eta_1 = 0`).
    prev_k: Option<Vec<f32>>,
    /// Bounded sliding rehearsal buffer `I_t` of up to `B` recent `(x_j, y_j)` pairs (Falcon-3).
    rehearsal: VecDeque<(Vec<f32>, Vec<f32>)>,
    /// Running trace sum `sum ||x_j||_2^2` for `O(1)` Falcon-3 trace bound.
    rehearsal_norm_sq_sum: f32,
    pub steps: u64,
}

impl FalconFwaState {
    pub fn new(cfg: FalconConfig, context_tag: Option<FalconContextTag>) -> Self {
        let sz = cfg.d_k.saturating_mul(cfg.d_v);
        Self {
            rehearsal: VecDeque::with_capacity(cfg.rehearsal_window.max(1) + 1),
            cfg,
            context_tag,
            s_mat: vec![0.0f32; sz],
            prev_k: None,
            rehearsal_norm_sq_sum: 0.0,
            steps: 0,
        }
    }

    pub fn reset(&mut self) {
        self.s_mat.fill(0.0);
        self.prev_k = None;
        self.rehearsal.clear();
        self.rehearsal_norm_sq_sum = 0.0;
        self.steps = 0;
    }

    /// Validates context binding before restoring a serialized state into a live engine.
    pub fn verify_context(&self, expected: &FalconContextTag) -> Result<(), String> {
        match &self.context_tag {
            Some(tag) if tag == expected => Ok(()),
            Some(tag) => Err(format!(
                "Falcon state context mismatch: expected ({}, {}, {}), found ({}, {}, {})",
                expected.model_version,
                expected.symbol,
                expected.session_id,
                tag.model_version,
                tag.symbol,
                tag.session_id
            )),
            None => Err("Falcon state missing required context_tag binding".to_string()),
        }
    }

    /// Applies one strictly causal read-after-write Falcon step for bar `t` and returns `o_t = S_t^T phi(q_t)`.
    ///
    /// - At `t = 1` (`prev_k` is `None`), `x_1 = 0` and `eta_1 = 0` per arXiv:2608.27763 boundary
    ///   conditions (`S_1 = S_0 = 0`, `o_1 = 0`), then stores `k_1` for `t = 2`.
    /// - At `t >= 2`, forms `x_t = phi(k_{t-1})`, `y_t = v_t`, updates `S_{t-1} -> S_t`,
    ///   computes readout `o_t = S_t^T phi(q_t)`, and stores `k_t` for `t + 1`.
    pub fn step(
        &mut self,
        q_t: &[f32],
        k_t: &[f32],
        v_t: &[f32],
        beta_override: Option<&[f32]>,
        lambda_override: Option<f32>,
    ) -> Result<Vec<f32>, String> {
        let dk = self.cfg.d_k;
        let dv = self.cfg.d_v;
        if q_t.len() != dk || k_t.len() != dk || v_t.len() != dv {
            return Err(format!(
                "FalconFwaState dimension mismatch: expected q,k={dk}, v={dv}; got q={}, k={}, v={}",
                q_t.len(),
                k_t.len(),
                v_t.len()
            ));
        }

        let lam = lambda_override.unwrap_or(self.cfg.lambda).max(0.0);
        let eps = self.cfg.eps.max(1e-12);
        self.steps += 1;

        if let Some(prev_k) = self.prev_k.take() {
            let x_t = apply_phi(&prev_k, self.cfg.phi, eps);
            let x_norm_sq: f32 = x_t.iter().map(|&v| v * v).sum();

            match self.cfg.variant {
                FalconVariant::Falcon1 => {
                    let beta = beta_override
                        .and_then(|b| b.first().copied())
                        .unwrap_or(self.cfg.beta)
                        .clamp(0.0, 1.999);
                    let eta = beta / (x_norm_sq + lam + eps);
                    let decay = (1.0 - eta * lam).clamp(-1.0, 1.0);
                    let pred = mat_t_vec(&self.s_mat, &x_t, dk, dv);
                    for i in 0..dk {
                        let xi = x_t[i];
                        let row = &mut self.s_mat[i * dv..(i + 1) * dv];
                        for j in 0..dv {
                            let r_j = v_t[j] - pred[j];
                            row[j] = decay * row[j] + eta * xi * r_j;
                        }
                    }
                }
                FalconVariant::Falcon2 => {
                    let denom = x_norm_sq + lam + eps;
                    let pred = mat_t_vec(&self.s_mat, &x_t, dk, dv);
                    let mut eta_vec = vec![0.0f32; dv];
                    let mut decay_vec = vec![1.0f32; dv];
                    let mut step_r = vec![0.0f32; dv];
                    for j in 0..dv {
                        let bj = beta_override
                            .and_then(|b| b.get(j).copied())
                            .or_else(|| self.cfg.beta_channels.get(j).copied())
                            .unwrap_or(self.cfg.beta)
                            .clamp(0.0, 1.999);
                        let ej = bj / denom;
                        eta_vec[j] = ej;
                        decay_vec[j] = (1.0 - lam * ej).clamp(-1.0, 1.0);
                        step_r[j] = ej * (v_t[j] - pred[j]);
                    }
                    for i in 0..dk {
                        let xi = x_t[i];
                        let row = &mut self.s_mat[i * dv..(i + 1) * dv];
                        for j in 0..dv {
                            row[j] = row[j] * decay_vec[j] + xi * step_r[j];
                        }
                    }
                }
                FalconVariant::Falcon3 => {
                    let win = self.cfg.rehearsal_window.max(1);
                    if self.rehearsal.len() >= win {
                        if let Some((old_x, _)) = self.rehearsal.pop_front() {
                            let old_sq: f32 = old_x.iter().map(|&v| v * v).sum();
                            self.rehearsal_norm_sq_sum = (self.rehearsal_norm_sq_sum - old_sq).max(0.0);
                        }
                    }
                    self.rehearsal_norm_sq_sum += x_norm_sq;
                    self.rehearsal.push_back((x_t, v_t.to_vec()));

                    let b_t = self.rehearsal.len() as f32;
                    let mu_b = match self.cfg.mu_mode {
                        MuBoundMode::TraceUpperBound => self.rehearsal_norm_sq_sum / b_t,
                        MuBoundMode::ExactGram => exact_gram_lambda_max(&self.rehearsal) / b_t,
                    };
                    let beta = beta_override
                        .and_then(|b| b.first().copied())
                        .unwrap_or(self.cfg.beta)
                        .clamp(0.0, 1.999);
                    let eta = beta / (mu_b + lam + eps);
                    let decay = (1.0 - eta * lam).clamp(-1.0, 1.0);
                    let scale = eta / b_t;

                    // Compute batch residual gradient strictly against S_{t-1} (pre-update)
                    let mut grad = vec![0.0f32; dk * dv];
                    for (xj, yj) in &self.rehearsal {
                        let pred = mat_t_vec(&self.s_mat, xj, dk, dv);
                        for i in 0..dk {
                            let xji = xj[i];
                            let g_row = &mut grad[i * dv..(i + 1) * dv];
                            for c in 0..dv {
                                g_row[c] += xji * (yj[c] - pred[c]);
                            }
                        }
                    }
                    for idx in 0..self.s_mat.len() {
                        self.s_mat[idx] = decay * self.s_mat[idx] + scale * grad[idx];
                    }
                }
            }
        }

        // Save k_t strictly for next bar t+1 (read-after-write next-latent alignment)
        self.prev_k = Some(k_t.to_vec());

        // Readout o_t = S_t^T phi(q_t)
        let phi_q = apply_phi(q_t, self.cfg.phi, eps);
        Ok(mat_t_vec(&self.s_mat, &phi_q, dk, dv))
    }

    /// Frobenius norm `||S_t||_F` diagnostic (useful for stability & drift monitoring).
    pub fn state_frobenius_norm(&self) -> f32 {
        self.s_mat.iter().map(|&v| v * v).sum::<f32>().sqrt()
    }
}

/// Applies feature map `phi(z)`.
pub fn apply_phi(z: &[f32], kind: PhiKind, eps: f32) -> Vec<f32> {
    match kind {
        PhiKind::Tanh => z.iter().map(|&v| v.tanh()).collect(),
        PhiKind::L2Norm => {
            let norm = z.iter().map(|&v| v * v).sum::<f32>().sqrt() + eps;
            z.iter().map(|&v| v / norm).collect()
        }
        PhiKind::Silu => z
            .iter()
            .map(|&v| {
                let s = 1.0 / (1.0 + (-v.clamp(-20.0, 20.0)).exp());
                v * s
            })
            .collect(),
    }
}

/// Computes `S^T x` for row-major `S in R^{dk x dv}` and `x in R^{dk}`.
#[inline]
fn mat_t_vec(s_mat: &[f32], x: &[f32], dk: usize, dv: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; dv];
    for i in 0..dk {
        let xi = x[i];
        if xi == 0.0 {
            continue;
        }
        let row = &s_mat[i * dv..(i + 1) * dv];
        for j in 0..dv {
            out[j] += xi * row[j];
        }
    }
    out
}

/// Computes `lambda_max(sum_{j in I_t} x_j x_j^T)` via power iteration on the tiny `B x B`
/// Gram matrix `G_{ab} = <x_a, x_b>` (shares identical nonzero eigenvalues with `sum x_j x_j^T`!).
fn exact_gram_lambda_max(buf: &VecDeque<(Vec<f32>, Vec<f32>)>) -> f32 {
    let b = buf.len();
    if b == 0 {
        return 0.0;
    }
    if b == 1 {
        return buf[0].0.iter().map(|&v| v * v).sum();
    }
    let mut g = vec![0.0f32; b * b];
    for r in 0..b {
        for c in r..b {
            let dot: f32 = buf[r]
                .0
                .iter()
                .zip(buf[c].0.iter())
                .map(|(&u, &v)| u * v)
                .sum();
            g[r * b + c] = dot;
            g[c * b + r] = dot;
        }
    }
    // 10 iterations of power iteration on tiny B x B symmetric PSD Gram matrix (B <= 16)
    let mut v = vec![1.0f32 / (b as f32).sqrt(); b];
    let mut w = vec![0.0f32; b];
    let mut rayleigh = 0.0f32;
    for _ in 0..10 {
        for r in 0..b {
            let mut acc = 0.0f32;
            for c in 0..b {
                acc += g[r * b + c] * v[c];
            }
            w[r] = acc;
        }
        let nrm = w.iter().map(|&u| u * u).sum::<f32>().sqrt();
        if nrm <= 1e-12 {
            return 0.0;
        }
        rayleigh = 0.0;
        for r in 0..b {
            v[r] = w[r] / nrm;
        }
        for r in 0..b {
            let mut acc = 0.0f32;
            for c in 0..b {
                acc += g[r * b + c] * v[c];
            }
            rayleigh += v[r] * acc;
        }
    }
    rayleigh.max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_stream(n: usize, dk: usize, dv: usize) -> Vec<(Vec<f32>, Vec<f32>, Vec<f32>)> {
        let mut out = Vec::with_capacity(n);
        for t in 0..n {
            let tf = t as f32;
            let q = (0..dk).map(|i| ((tf * 0.23 + i as f32 * 0.7).sin()) * 0.9).collect();
            let k = (0..dk).map(|i| ((tf * 0.17 + i as f32 * 0.5).cos()) * 0.9).collect();
            let v = (0..dv).map(|j| ((tf * 0.31 + j as f32 * 0.4).sin()) * 0.8).collect();
            out.push((q, k, v));
        }
        out
    }

    #[test]
    fn falcon_boundary_and_strict_causality_hold_for_all_variants() {
        let base = synth_stream(30, 8, 6);
        let mut mutated = base.clone();
        for t in 15..30 {
            for x in &mut mutated[t].0 { *x *= -7.0; }
            for x in &mut mutated[t].1 { *x *= 9.0; }
            for x in &mut mutated[t].2 { *x *= -5.0; }
        }

        for variant in [FalconVariant::Falcon1, FalconVariant::Falcon2, FalconVariant::Falcon3] {
            let mut cfg = FalconConfig::falcon2_multi_timescale(8, 6);
            cfg.variant = variant;
            let mut s1 = FalconFwaState::new(cfg.clone(), None);
            let mut s2 = FalconFwaState::new(cfg, None);

            for t in 0..15 {
                let o1 = s1.step(&base[t].0, &base[t].1, &base[t].2, None, None).unwrap();
                let o2 = s2.step(&mutated[t].0, &mutated[t].1, &mutated[t].2, None, None).unwrap();
                if t == 0 {
                    // Exact arXiv:2608.27763 boundary: x_1 = 0, eta_1 = 0 -> S_1 = 0 -> o_1 = 0
                    assert!(o1.iter().all(|&v| v == 0.0));
                }
                assert_eq!(o1, o2, "causality breach at t={t} for {variant:?}");
            }
        }
    }

    #[test]
    fn falcon_odd_phi_preserves_exact_buy_sell_sign_equivariance() {
        let stream = synth_stream(24, 8, 6);
        for variant in [FalconVariant::Falcon1, FalconVariant::Falcon2, FalconVariant::Falcon3] {
            for phi in [PhiKind::Tanh, PhiKind::L2Norm] {
                let mut cfg = FalconConfig::falcon2_multi_timescale(8, 6);
                cfg.variant = variant;
                cfg.phi = phi;
                let mut pos = FalconFwaState::new(cfg.clone(), None);
                let mut neg = FalconFwaState::new(cfg, None);

                for (q, k, v) in &stream {
                    let qn: Vec<f32> = q.iter().map(|&x| -x).collect();
                    let kn: Vec<f32> = k.iter().map(|&x| -x).collect();
                    let vn: Vec<f32> = v.iter().map(|&x| -x).collect();
                    let op = pos.step(q, k, v, None, None).unwrap();
                    let on = neg.step(&qn, &kn, &vn, None, None).unwrap();
                    for (a, b) in op.iter().zip(on.iter()) {
                        assert!(
                            (a + b).abs() < 1e-5,
                            "sign-equivariance breach for {variant:?}/{phi:?}: {a} vs {b}"
                        );
                    }
                    for (sp, sn) in pos.s_mat.iter().zip(neg.s_mat.iter()) {
                        assert!(
                            (sp - sn).abs() < 1e-5,
                            "fast-weight S_t invariance breach for {variant:?}/{phi:?}: {sp} vs {sn}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn falcon2_separates_fast_vs_slow_channels_and_falcon3_resists_whipsaw_shock() {
        // 1. Falcon-2: fast channel adapts much more quickly than slow channel to a regime step
        let cfg2 = FalconConfig::falcon2_multi_timescale(4, 4);
        let mut f2 = FalconFwaState::new(cfg2, None);
        let k_const = [1.0f32, 0.0, 0.0, 0.0];
        let v_step = [1.0f32, 1.0, 1.0, 1.0];
        let _ = f2.step(&k_const, &k_const, &v_step, None, None).unwrap();
        let o2 = f2.step(&k_const, &k_const, &v_step, None, None).unwrap();
        assert!(
            o2[3] > o2[0] * 3.0,
            "Falcon-2 fast channel should adapt >3x faster than slow channel: {:?}",
            o2
        );

        // 2. Falcon-3 (B=4 rehearsal) should resist a 1-bar outlier whipsaw shock better than Falcon-1
        let mut cfg1 = FalconConfig::falcon3_rehearsal(4, 4, 1);
        cfg1.variant = FalconVariant::Falcon1;
        let cfg3 = FalconConfig::falcon3_rehearsal(4, 4, 4);
        let mut f1 = FalconFwaState::new(cfg1, None);
        let mut f3 = FalconFwaState::new(cfg3, None);
        let v_clean = [1.0f32; 4];
        let v_whipsaw = [-6.0f32; 4];
        for _ in 0..10 {
            let _ = f1.step(&k_const, &k_const, &v_clean, None, None).unwrap();
            let _ = f3.step(&k_const, &k_const, &v_clean, None, None).unwrap();
        }
        let o1_shock = f1.step(&k_const, &k_const, &v_whipsaw, None, None).unwrap();
        let o3_shock = f3.step(&k_const, &k_const, &v_whipsaw, None, None).unwrap();
        assert!(
            o3_shock[0] > o1_shock[0] + 0.5,
            "Falcon-3 B=4 rehearsal must dampen single-bar whipsaw: f3={} vs f1={}",
            o3_shock[0],
            o1_shock[0]
        );
    }

    #[test]
    fn falcon_context_tag_blocks_cross_symbol_or_cross_model_replay() {
        let tag_a = FalconContextTag {
            model_version: "nexus-v12-wave10".into(),
            symbol: "EURUSD".into(),
            session_id: "sess-1".into(),
        };
        let tag_b = FalconContextTag {
            model_version: "nexus-v12-wave10".into(),
            symbol: "BTCUSD".into(),
            session_id: "sess-1".into(),
        };
        let state = FalconFwaState::new(FalconConfig::falcon2_multi_timescale(4, 4), Some(tag_a.clone()));
        assert!(state.verify_context(&tag_a).is_ok());
        assert!(state.verify_context(&tag_b).is_err());
    }
}
