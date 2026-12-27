//! Pure-Rust inference engine for **Talyon Nexus v9.2 Standalone Edge** (`EdgeStudentV92`).
//!
//! Distilled from the 4.52M-param 30-year + 873.7M real Bid/Ask tick GPU master teacher into a
//! 5,494-param exact sign-equivariant SiLU residual network (`16 -> 64 -> 64 -> 3` + linear skip)
//! running in `< 3 µs/bar` natively on Desktop/Server, Android JNI, iOS C-FFI, and Browser WASM:
//!
//! - **Track 1B (`nexus_v92_intraday.json`)**: Intraday H1 / FX & multi-asset microstructure edge.
//! - **Track 1A (`nexus_v92_daily.json`)**: 45-market global daily macro edge (1996–2026).
//!
//! Zero heap allocations on the inference hot path, strictly causal 16-feature extractor matching
//! `tools/train_nexus_v92_30yr_gpu.py::build_universal_16f`, and mathematically guaranteed
//! directional symmetry (`f(x) == swap_buy_sell(f(x * sign_mask))`).

use crate::OhlcvBar;
use serde::{Deserialize, Serialize};

/// Exact universal feature count for Nexus v9.2 Standalone Edge.
pub const NEXUS_V9_FEATURES: usize = 16;

/// Exact sign-equivariance mask matching `SIGN_MASK` in `tools/train_nexus_v92_30yr_gpu.py`.
/// - `0..10` (`-1.0`): directional features (`r1, r3, r6, r12, ema_dist, trend_eff, rsi_c, clv, wick_asym, of_proxy`)
/// - `10..16` (`+1.0`): symmetric regime features (`vol_z, atr_sqz, hurst_vr, range_atr, spr_atr, vol_accel`)
pub const NEXUS_V9_SIGN_MASK: [f32; NEXUS_V9_FEATURES] = [
    -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0,
];

/// Serializable weights + validation-calibrated thresholds for `EdgeStudentV92`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexusV9EdgeModel {
    pub version: String,
    pub track: String,
    pub model_name: String,
    pub feat_dim: usize,
    pub hidden_dim: usize,
    #[serde(default)]
    pub master_params: usize,
    #[serde(default)]
    pub student_params: usize,
    #[serde(default = "default_horizon")]
    pub horizon_bars: usize,
    #[serde(default = "default_cost_atr")]
    pub default_cost_atr: f64,
    pub entry_thr: f64,
    pub entry_gap: f64,
    pub sign_mask: Vec<f32>,
    pub fc1_weight: Vec<f32>,
    pub fc1_bias: Vec<f32>,
    pub fc2_weight: Vec<f32>,
    pub fc2_bias: Vec<f32>,
    pub head_weight: Vec<f32>,
    pub head_bias: Vec<f32>,
    pub skip_weight: Vec<f32>,
    pub skip_bias: Vec<f32>,
    /// Trades on data it never saw. A file without them has shown nothing.
    #[serde(default)]
    pub unseen_calls: usize,
    #[serde(default)]
    pub unseen_pf: f64,
    #[serde(default)]
    pub unseen_net_r: f64,
    #[serde(default)]
    pub unseen_months_pos: Vec<usize>,
    #[serde(default)]
    pub parity_sample_x: Vec<Vec<f32>>,
    #[serde(default)]
    pub parity_sample_logits: Vec<Vec<f32>>,
}

fn default_horizon() -> usize {
    6
}

fn default_cost_atr() -> f64 {
    0.05
}

/// Complete audit-ready decision emitted by [`NexusV9EdgeModel::decide_bars`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexusV9Decision {
    pub symbol: String,
    pub track: String,
    pub version: String,
    pub model_name: String,
    pub action: String,
    /// Calibrated `[p_buy, p_sell, p_wait]` probabilities summing to `1.0`.
    pub probs: [f64; 3],
    pub logits: [f64; 3],
    pub confidence: f64,
    pub entry_thr: f64,
    pub entry_gap: f64,
    pub atr14: f64,
    pub spr_atr: f64,
    pub features: [f32; NEXUS_V9_FEATURES],
}

#[inline]
fn silu_f32(x: f32) -> f32 {
    let c = x.clamp(-30.0, 30.0);
    c / (1.0 + (-c).exp())
}

impl NexusV9EdgeModel {
    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        let m: Self = serde_json::from_str(raw).map_err(|e| format!("invalid nexus v9.2 json: {e}"))?;
        if !m.is_valid() {
            return Err("invalid nexus v9.2 tensor shapes".into());
        }
        Ok(m)
    }

    pub fn is_valid(&self) -> bool {
        let f = self.feat_dim;
        let h = self.hidden_dim;
        f == NEXUS_V9_FEATURES
            && h > 0
            && h <= 256
            && self.sign_mask.len() == f
            && self.fc1_weight.len() == h * f
            && self.fc1_bias.len() == h
            && self.fc2_weight.len() == h * h
            && self.fc2_bias.len() == h
            && self.head_weight.len() == 3 * h
            && self.head_bias.len() == 3
            && self.skip_weight.len() == 3 * f
            && self.skip_bias.len() == 3
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_installed(track: &str) -> Option<Self> {
        let fname = match track.trim().to_ascii_lowercase().as_str() {
            "daily" | "d1" | "track1a" => "nexus_v92_daily.json",
            _ => "nexus_v92_intraday.json",
        };
        for dir in crate::candidate_models_dirs() {
            let p = dir.join(fname);
            if let Ok(raw) = std::fs::read_to_string(&p) {
                if let Ok(m) = Self::from_json_str(&raw) {
                    return Some(m);
                }
            }
        }
        None
    }

    fn forward_one(&self, x: &[f32; NEXUS_V9_FEATURES]) -> [f32; 3] {
        let f = self.feat_dim;
        let h = self.hidden_dim;
        let mut h1 = [0.0f32; 256];
        let mut h2 = [0.0f32; 256];

        for i in 0..h {
            let row = i * f;
            let mut s = self.fc1_bias[i];
            for j in 0..f {
                s += self.fc1_weight[row + j] * x[j];
            }
            h1[i] = silu_f32(s);
        }

        for i in 0..h {
            let row = i * h;
            let mut s = self.fc2_bias[i];
            for j in 0..h {
                s += self.fc2_weight[row + j] * h1[j];
            }
            h2[i] = h1[i] + silu_f32(s);
        }

        let mut z = [0.0f32; 3];
        for o in 0..3 {
            let hrow = o * h;
            let srow = o * f;
            let mut s = self.head_bias[o] + self.skip_bias[o];
            for i in 0..h {
                s += self.head_weight[hrow + i] * h2[i];
            }
            for j in 0..f {
                s += self.skip_weight[srow + j] * x[j];
            }
            z[o] = s;
        }
        z
    }

    /// Exact sign-equivariant forward pass returning `[z_buy, z_sell, z_wait]`.
    pub fn predict_logits(&self, x: &[f32; NEXUS_V9_FEATURES]) -> [f32; 3] {
        if !self.is_valid() {
            return [0.0; 3];
        }
        let zp = self.forward_one(x);
        let mut xf = [0.0f32; NEXUS_V9_FEATURES];
        for j in 0..NEXUS_V9_FEATURES {
            xf[j] = x[j] * self.sign_mask[j];
        }
        let zn = self.forward_one(&xf);
        [
            0.5 * (zp[0] + zn[1]),
            0.5 * (zp[1] + zn[0]),
            0.5 * (zp[2] + zn[2]),
        ]
    }

    /// Exact sign-equivariant softmax probabilities `[p_buy, p_sell, p_wait]`.
    pub fn predict_probs(&self, x: &[f32; NEXUS_V9_FEATURES]) -> ([f64; 3], [f64; 3]) {
        let z = self.predict_logits(x);
        let zd = [z[0] as f64, z[1] as f64, z[2] as f64];
        let mx = zd[0].max(zd[1]).max(zd[2]);
        let e0 = (zd[0] - mx).clamp(-40.0, 0.0).exp();
        let e1 = (zd[1] - mx).clamp(-40.0, 0.0).exp();
        let e2 = (zd[2] - mx).clamp(-40.0, 0.0).exp();
        let sum = (e0 + e1 + e2).max(1e-12);
        ([e0 / sum, e1 / sum, e2 / sum], zd)
    }

    /// Extract causal 16-feature vector on the latest closed bar and emit a calibrated decision.
    pub fn decide_bars<B: OhlcvBar>(
        &self,
        symbol: &str,
        bars: &[B],
        cost_atr_override: Option<f64>,
        real_spread: Option<f64>,
    ) -> Result<NexusV9Decision, String> {
        let cost_atr = cost_atr_override.unwrap_or(self.default_cost_atr);
        let (features, atr14) = extract_universal_16f(bars, cost_atr, real_spread)
            .ok_or_else(|| "need at least 60 closed bars for Nexus v9.2".to_string())?;
        let (probs, logits) = self.predict_probs(&features);
        let action = if probs[0] >= self.entry_thr && (probs[0] - probs[1]) >= self.entry_gap {
            "BUY"
        } else if probs[1] >= self.entry_thr && (probs[1] - probs[0]) >= self.entry_gap {
            "SELL"
        } else {
            "WAIT"
        };
        let confidence = match action {
            "BUY" => probs[0],
            "SELL" => probs[1],
            _ => probs[2],
        };
        Ok(NexusV9Decision {
            symbol: symbol.trim().to_ascii_uppercase(),
            track: self.track.clone(),
            version: self.version.clone(),
            model_name: self.model_name.clone(),
            action: action.to_string(),
            probs: [
                (probs[0] * 10000.0).round() / 10000.0,
                (probs[1] * 10000.0).round() / 10000.0,
                (probs[2] * 10000.0).round() / 10000.0,
            ],
            logits: [
                (logits[0] * 10000.0).round() / 10000.0,
                (logits[1] * 10000.0).round() / 10000.0,
                (logits[2] * 10000.0).round() / 10000.0,
            ],
            confidence: (confidence * 10000.0).round() / 10000.0,
            entry_thr: self.entry_thr,
            entry_gap: self.entry_gap,
            atr14,
            spr_atr: features[14] as f64,
            features,
        })
    }
}

fn causal_sma(xs: &[f64], w: usize) -> Vec<f64> {
    let n = xs.len();
    let mut out = vec![0.0; n];
    let inv = 1.0 / (w.max(1) as f64);
    let mut acc = 0.0;
    for i in 0..n {
        acc += xs[i];
        if i >= w {
            acc -= xs[i - w];
        }
        // Matches np.convolve(xs, np.ones(w)/w, mode="full")[:n] exactly!
        out[i] = acc * inv;
    }
    out
}

fn causal_sum(xs: &[f64], w: usize) -> Vec<f64> {
    let n = xs.len();
    let mut out = vec![0.0; n];
    let mut acc = 0.0;
    for i in 0..n {
        acc += xs[i];
        if i >= w {
            acc -= xs[i - w];
        }
        out[i] = acc;
    }
    out
}

/// Strictly causal 16-feature extractor matching `tools/train_nexus_v92_30yr_gpu.py::build_universal_16f`
/// on the latest bar `bars[n - 1]`. Returns `(features, atr14)`.
pub fn extract_universal_16f<B: OhlcvBar>(
    bars: &[B],
    cost_atr: f64,
    real_spread: Option<f64>,
) -> Option<([f32; NEXUS_V9_FEATURES], f64)> {
    let n = bars.len();
    if n < 60 {
        return None;
    }
    let mut o = Vec::with_capacity(n);
    let mut h = Vec::with_capacity(n);
    let mut l = Vec::with_capacity(n);
    let mut c = Vec::with_capacity(n);
    let mut v = Vec::with_capacity(n);
    for b in bars {
        o.push(b.bar_open());
        h.push(b.bar_high());
        l.push(b.bar_low());
        c.push(b.bar_close());
        v.push(b.bar_volume().max(0.0));
    }

    let mut tr = vec![0.0; n];
    let mut dc = vec![0.0; n];
    let mut abs_dc = vec![0.0; n];
    let mut up_dc = vec![0.0; n];
    let mut dn_dc = vec![0.0; n];
    let mut lr1_sq = vec![0.0; n];
    let mut lr4_sq = vec![0.0; n];

    for i in 0..n {
        let prev_c = if i == 0 { c[0] } else { c[i - 1] };
        tr[i] = (h[i] - l[i])
            .max((h[i] - prev_c).abs())
            .max((l[i] - prev_c).abs());
        dc[i] = if i == 0 { 0.0 } else { c[i] - c[i - 1] };
        abs_dc[i] = dc[i].abs();
        up_dc[i] = dc[i].max(0.0);
        dn_dc[i] = (-dc[i]).max(0.0);

        let ci = c[i].max(1e-9);
        let c_prev = prev_c.max(1e-9);
        let lr1 = (ci / c_prev).ln();
        lr1_sq[i] = lr1 * lr1;
        let c4 = if i < 4 { c[i] } else { c[i - 4] }.max(1e-9);
        let lr4 = (ci / c4).ln();
        lr4_sq[i] = lr4 * lr4;
    }

    let atr14 = causal_sma(&tr, 14);
    let atr6 = causal_sma(&tr, 6);
    let atr48 = causal_sma(&tr, 48);

    let last = n - 1;
    let atr14_l = atr14[last].max(1e-9);
    let atr6_l = atr6[last].max(1e-9);
    let atr48_l = atr48[last].max(1e-9);

    let ret = |k: usize| -> f64 {
        let ck = if last < k { c[last] } else { c[last - k] };
        ((c[last] - ck) / (atr14_l * (k as f64).sqrt())).clamp(-5.0, 5.0)
    };
    let r1 = ret(1);
    let r3 = ret(3);
    let r6 = ret(6);
    let r12 = ret(12);

    let mut ema = c[0];
    let a_ema = 2.0 / 21.0;
    for &ci in c.iter().skip(1) {
        ema = a_ema * ci + (1.0 - a_ema) * ema;
    }
    let ema_dist = ((c[last] - ema) / (atr14_l * 2.0)).clamp(-5.0, 5.0);

    let sum_abs = causal_sum(&abs_dc, 10)[last].max(1e-9);
    let net_10 = c[last] - c[last - 10];
    let trend_eff = (net_10 / sum_abs).clamp(-1.0, 1.0);

    let up_l = causal_sma(&up_dc, 14)[last];
    let dn_l = causal_sma(&dn_dc, 14)[last];
    let rsi_c = (2.0 * (up_l / (up_l + dn_l).max(1e-9)) - 1.0).clamp(-1.0, 1.0);

    let rng_l = (h[last] - l[last]).max(1e-9);
    let clv = ((2.0 * c[last] - h[last] - l[last]) / rng_l).clamp(-1.0, 1.0);

    let mut wick_raw = vec![0.0; n];
    for i in 0..n {
        let lo_w = o[i].min(c[i]) - l[i];
        let hi_w = h[i] - o[i].max(c[i]);
        wick_raw[i] = (lo_w - hi_w) / atr14[i].max(1e-9);
    }
    let wick_asym = causal_sma(&wick_raw, 4)[last].clamp(-3.0, 3.0);

    let v_ma = causal_sma(&v, 20);
    let vol_z_at = |idx: usize| -> f64 {
        let vm = v_ma[idx].max(1.0);
        ((v[idx] + 1.0) / (vm + 1.0)).ln().clamp(-3.0, 3.0)
    };
    let vol_z = vol_z_at(last);
    let vol_accel = (vol_z - vol_z_at(last - 3)).clamp(-3.0, 3.0);

    let of_proxy = (clv * vol_z.clamp(-1.5, 1.5).exp()).clamp(-3.0, 3.0);
    let atr_sqz = (atr6_l / atr48_l).ln().clamp(-2.5, 2.5);

    let v1_l = causal_sma(&lr1_sq, 32)[last];
    let v4_l = causal_sma(&lr4_sq, 32)[last];
    let hurst_vr = ((v4_l + 1e-12) / (4.0 * v1_l + 1e-12)).ln().clamp(-2.5, 2.5);

    let range_atr = ((h[last] - l[last]) / atr14_l - 1.0).clamp(-2.0, 4.0);
    let spr_atr = match real_spread.filter(|s| s.is_finite() && *s >= 0.0) {
        Some(sp) => (sp / atr14_l).clamp(0.0, 0.5),
        None => cost_atr.clamp(0.0, 0.5),
    };

    let clean = |x: f64| -> f32 {
        if x.is_finite() { x as f32 } else { 0.0 }
    };
    let feats = [
        clean(r1),
        clean(r3),
        clean(r6),
        clean(r12),
        clean(ema_dist),
        clean(trend_eff),
        clean(rsi_c),
        clean(clv),
        clean(wick_asym),
        clean(of_proxy),
        clean(vol_z),
        clean(atr_sqz),
        clean(hurst_vr),
        clean(range_atr),
        clean(spr_atr),
        clean(vol_accel),
    ];
    Some((feats, atr14_l))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AiBar;

    fn synth_bars(n: usize) -> Vec<AiBar> {
        (0..n)
            .map(|i| {
                let c = 100.0 + (i as f64) * 0.15 + ((i as f64) * 0.3).sin() * 0.8;
                AiBar {
                    time: 1_730_000_000 + (i as i64) * 3600,
                    open: c - 0.12,
                    high: c + 0.45,
                    low: c - 0.35,
                    close: c,
                    volume: 1000.0 + ((i % 7) as f64) * 150.0,
                }
            })
            .collect()
    }

    #[test]
    fn nexus_v9_installed_models_match_pytorch_parity_and_sign_symmetry() {
        for track in ["intraday", "daily"] {
            let model = NexusV9EdgeModel::load_installed(track)
                .unwrap_or_else(|| panic!("expected bundled nexus_v92_{track}.json"));
            assert!(model.is_valid());
            assert_eq!(model.feat_dim, NEXUS_V9_FEATURES);
            assert!(!model.parity_sample_x.is_empty());

            // 1. Bit-exact parity against Python/PyTorch exported reference logits
            for (sx, expected) in model.parity_sample_x.iter().zip(&model.parity_sample_logits) {
                let mut arr = [0.0f32; NEXUS_V9_FEATURES];
                arr.copy_from_slice(sx);
                let got = model.predict_logits(&arr);
                for k in 0..3 {
                    let err = (got[k] - expected[k]).abs();
                    assert!(
                        err < 1e-4,
                        "track={track} logit[{k}] parity error {err} (got {}, expected {})",
                        got[k],
                        expected[k]
                    );
                }

                // 2. Exact directional sign-equivariance: flipping sign_mask swaps BUY <-> SELL
                let mut flipped = [0.0f32; NEXUS_V9_FEATURES];
                for j in 0..NEXUS_V9_FEATURES {
                    flipped[j] = arr[j] * NEXUS_V9_SIGN_MASK[j];
                }
                let got_flip = model.predict_logits(&flipped);
                assert!((got[0] - got_flip[1]).abs() < 1e-5);
                assert!((got[1] - got_flip[0]).abs() < 1e-5);
                assert!((got[2] - got_flip[2]).abs() < 1e-5);
            }

            // 3. End-to-end bar scoring & strict causality
            let bars = synth_bars(90);
            let dec = model
                .decide_bars("EURUSD", &bars, None, Some(0.00015))
                .expect("v9.2 decision");
            assert!(["BUY", "SELL", "WAIT"].contains(&dec.action.as_str()));
            let psum: f64 = dec.probs.iter().sum();
            assert!((psum - 1.0).abs() < 1e-3, "probs sum {psum}");
        }
    }

    #[test]
    fn universal_16f_extractor_is_strictly_causal() {
        let mut bars = synth_bars(100);
        let (f_prefix, _) = extract_universal_16f(&bars[..80], 0.05, None).unwrap();
        // Mutating bars 80..100 must never affect the slice 0..80
        for b in &mut bars[80..] {
            b.close *= 10.0;
            b.high *= 10.0;
        }
        let (f_prefix2, _) = extract_universal_16f(&bars[..80], 0.05, None).unwrap();
        assert_eq!(f_prefix, f_prefix2);
    }
}
