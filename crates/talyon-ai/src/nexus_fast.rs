//! Ultra-Low-Latency Cache-Packed `f32` Zero-Allocation Nexus v6 Inference Kernel.
//!
//! Compiles any [`NexusKernel`] once into a flat `f32` representation (`CompiledNexusKernel`)
//! with:
//! - **Zero heap allocations** per bar via reusable [`NexusScratch`] arena.
//! - **Pre-RMSNormalized Engram tables** (eliminates per-bar `sqrt`/div on every lookup).
//! - **4-way unrolled FMA-friendly dot products** (auto-vectorizes to AVX2/NEON/WASM-SIMD).
//! - **Zero-alloc stack-buffered Temporal GDP** & branchless `ObliviousGbdt` evaluation.
//! - Full support for Nexus v4/v5/v6 (`ChebyKAN`, `ObliviousGbdt`, `TemporalGdp`, `TemporalEngram`,
//!   multi-seed ensembles, Bid/Ask Sign-Equivariance, TokenSpeed K=1 early-exit, Vol-Spread Gate).

use crate::nexus_kernel::{
    ControlState, NexusKernel, NexusOutput, SEQ_BAR_FEATURES, SEQ_BAR_SIGN_MASK, engram_hash,
    engram_quantize_bin,
};

#[inline(always)]
fn dot4_f32(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    let mut s0 = 0.0f32;
    let mut s1 = 0.0f32;
    let mut s2 = 0.0f32;
    let mut s3 = 0.0f32;
    let chunks = n / 4;
    let mut i = 0;
    for _ in 0..chunks {
        s0 += a[i] * b[i];
        s1 += a[i + 1] * b[i + 1];
        s2 += a[i + 2] * b[i + 2];
        s3 += a[i + 3] * b[i + 3];
        i += 4;
    }
    let mut sum = (s0 + s1) + (s2 + s3);
    while i < n {
        sum += a[i] * b[i];
        i += 1;
    }
    sum
}

#[inline(always)]
fn sigmoid_f32(x: f32) -> f32 {
    if x >= 0.0 {
        1.0 / (1.0 + (-x).exp())
    } else {
        let e = x.exp();
        e / (1.0 + e)
    }
}

#[inline(always)]
fn silu_f32(x: f32) -> f32 {
    x * sigmoid_f32(x)
}

#[inline(always)]
fn softplus_f32(x: f32) -> f32 {
    if x > 20.0 { x } else { (1.0 + x.exp()).ln() }
}

#[inline(always)]
fn softmax3_f32(z: [f32; 3]) -> [f64; 3] {
    let m = z[0].max(z[1]).max(z[2]);
    let e0 = (z[0] - m).exp() as f64;
    let e1 = (z[1] - m).exp() as f64;
    let e2 = (z[2] - m).exp() as f64;
    let s = (e0 + e1 + e2).max(1e-12);
    [e0 / s, e1 / s, e2 / s]
}

#[inline(always)]
fn layer_norm_f32(x: &[f32], g: &[f32], b: &[f32], out: &mut [f32]) {
    let n = x.len();
    if n == 0 {
        return;
    }
    let mut mean = 0.0f32;
    for &v in x {
        mean += v;
    }
    mean /= n as f32;
    let mut var = 0.0f32;
    for &v in x {
        let d = v - mean;
        var += d * d;
    }
    let inv = 1.0 / (var / n as f32 + 1e-5).sqrt();
    for i in 0..n {
        out[i] = (x[i] - mean) * inv * g[i] + b[i];
    }
}

#[inline(always)]
fn rms_norm_f32(x: &[f32], out: &mut [f32]) {
    let n = x.len();
    if n == 0 {
        return;
    }
    let mut ms = 0.0f32;
    for &v in x {
        ms += v * v;
    }
    let inv = 1.0 / (ms / n as f32 + 1e-6).sqrt();
    for i in 0..n {
        out[i] = x[i] * inv;
    }
}

#[inline(always)]
fn bar_motif_token_f32(bar: &[f32; SEQ_BAR_FEATURES]) -> u64 {
    let b0 = engram_quantize_bin(bar[0] as f64);
    let b1 = engram_quantize_bin((bar[1] * 2.0) as f64);
    let b2 = engram_quantize_bin(bar[4] as f64);
    (b0 * 5 + b1) * 5 + b2
}

#[derive(Debug, Clone)]
struct CompiledEngram {
    groups: Vec<Vec<usize>>,
    seeds: Vec<u64>,
    table_size: usize,
    /// Pre-RMSNormalized lookup table (`num_heads * table_size * embed_dim`).
    tables_rms: Vec<f32>,
    gate_bias: Vec<f32>,
    scale_per_head: f32,
}

#[derive(Debug, Clone)]
struct CompiledTemporalEngram {
    ngram_lens: Vec<usize>,
    seeds: Vec<u64>,
    table_size: usize,
    tables_rms: Vec<f32>,
    gate_bias: Vec<f32>,
    scale_per_head: f32,
}

#[derive(Debug, Clone)]
struct CompiledTemporalGdp {
    n_heads: usize,
    d_head: usize,
    dim: usize,
    n_householder: usize,
    w_in: Vec<f32>,
    b_in: Vec<f32>,
    w_g: Vec<f32>,
    b_g: Vec<f32>,
    w_k: Vec<f32>,
    w_v: Vec<f32>,
    w_b: Vec<f32>,
    b_b: Vec<f32>,
    w_q: Vec<f32>,
    w_o: Vec<f32>,
    w_out: Vec<f32>,
    seq_scale: f32,
}

#[derive(Debug, Clone)]
struct CompiledChebyKan {
    w_t2: Vec<f32>,
    w_t3: Vec<f32>,
    scale: f32,
}

#[derive(Debug, Clone)]
struct CompiledObliviousTree {
    features: [usize; 6],
    thresholds: [f32; 6],
    leaf_logits: Vec<f32>,
}

#[derive(Debug, Clone)]
struct CompiledGbdt {
    depth: usize,
    trees: Vec<CompiledObliviousTree>,
    weight: f32,
    bias: [f32; 3],
}

#[derive(Debug, Clone)]
struct CompiledMember {
    feat_dim: usize,
    d_model: usize,
    ffn_dim: usize,
    max_loops: usize,
    use_sym: bool,
    sign_mask: Vec<f32>,
    elastic_min_prob: f64,
    inv_temp: f32,

    w_in: Vec<f32>,
    b_in: Vec<f32>,
    ln_in_g: Vec<f32>,
    ln_in_b: Vec<f32>,

    engram: Option<CompiledEngram>,
    temporal_engram: Option<CompiledTemporalEngram>,
    temporal_gdp: Option<CompiledTemporalGdp>,
    cheby_kan: Option<CompiledChebyKan>,
    gbdt: Option<CompiledGbdt>,

    loop_emb: Vec<f32>,
    w_reinject: Vec<f32>,
    ln_loop_g: Vec<f32>,
    ln_loop_b: Vec<f32>,
    w_ff1: Vec<f32>,
    b_ff1: Vec<f32>,
    w_ff2: Vec<f32>,
    b_ff2: Vec<f32>,
    w_seam: Vec<f32>,
    b_seam: Vec<f32>,

    ln_out_g: Vec<f32>,
    ln_out_b: Vec<f32>,
    w_out: Vec<f32>,
    b_out: [f32; 3],
    has_skip: bool,
    w_skip: Vec<f32>,
    b_skip: [f32; 3],
    has_vol: bool,
    w_vol: Vec<f32>,
    b_vol: f32,
    w_vol_skip: Vec<f32>,
}

/// Reusable zero-allocation scratchpad for [`CompiledNexusKernel::predict_fast`].
#[derive(Debug, Clone)]
pub struct NexusScratch {
    x_f32: Vec<f32>,
    seq_f32: Vec<[f32; SEQ_BAR_FEATURES]>,
    kan_t2: Vec<f32>,
    kan_t3: Vec<f32>,
    pre: Vec<f32>,
    h_rms: Vec<f32>,
    u_loop: Vec<f32>,
    hid: Vec<f32>,
    delta: Vec<f32>,
    hn_out: Vec<f32>,
    // GDP scratch (max dim 64, max d_head 16)
    gdp_s: Vec<f32>,
    gdp_u: Vec<f32>,
    gdp_q: Vec<f32>,
    gdp_o: Vec<f32>,
    gdp_y: Vec<f32>,
    gdp_k: Vec<f32>,
    gdp_v: Vec<f32>,
}

impl NexusScratch {
    pub fn new(kernel: &CompiledNexusKernel) -> Self {
        let f = kernel.feat_dim.max(1);
        let d = kernel.max_d_model.max(1);
        let ff = kernel.max_ffn_dim.max(1);
        let gdp_dim = kernel.max_gdp_dim.max(1);
        let gdp_state = kernel.max_gdp_state.max(1);
        Self {
            x_f32: vec![0.0; f],
            seq_f32: Vec::with_capacity(16),
            kan_t2: vec![0.0; f],
            kan_t3: vec![0.0; f],
            pre: vec![0.0; d],
            h_rms: vec![0.0; d],
            u_loop: vec![0.0; d],
            hid: vec![0.0; ff],
            delta: vec![0.0; d],
            hn_out: vec![0.0; d],
            gdp_s: vec![0.0; gdp_state],
            gdp_u: vec![0.0; gdp_dim],
            gdp_q: vec![0.0; gdp_dim],
            gdp_o: vec![0.0; gdp_dim],
            gdp_y: vec![0.0; gdp_dim],
            gdp_k: vec![0.0; gdp_dim],
            gdp_v: vec![0.0; gdp_dim],
        }
    }
}

/// Cache-packed `f32` compiled representation of a [`NexusKernel`] (including all ensemble members).
#[derive(Debug, Clone)]
pub struct CompiledNexusKernel {
    pub feat_dim: usize,
    max_d_model: usize,
    max_ffn_dim: usize,
    max_gdp_dim: usize,
    max_gdp_state: usize,
    max_spread_to_vol: f64,
    vol_in_log1p_scale: bool,
    members: Vec<CompiledMember>,
}

fn to_f32(v: &[f64]) -> Vec<f32> {
    v.iter().map(|&x| x as f32).collect()
}

fn pre_rms_tables(raw: &[f64], total_rows: usize, d: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; total_rows * d];
    for r in 0..total_rows {
        let base = r * d;
        let mut ms = 0.0f64;
        for j in 0..d {
            let v = raw[base + j];
            ms += v * v;
        }
        let inv = 1.0 / (ms / d as f64 + 1e-6).sqrt();
        for j in 0..d {
            out[base + j] = (raw[base + j] * inv) as f32;
        }
    }
    out
}

impl CompiledMember {
    fn from_kernel(k: &NexusKernel) -> Self {
        let f = k.feat_dim;
        let d = k.d_model;
        let engram = k.engram.as_ref().map(|e| {
            let rows = e.groups.len() * e.table_size;
            CompiledEngram {
                groups: e.groups.clone(),
                seeds: e.seeds.clone(),
                table_size: e.table_size,
                tables_rms: pre_rms_tables(&e.tables, rows, e.embed_dim),
                gate_bias: to_f32(&e.gate_bias),
                scale_per_head: (e.mem_scale / e.groups.len() as f64) as f32,
            }
        });
        let temporal_engram = k.temporal_engram.as_ref().map(|e| {
            let rows = e.ngram_lens.len() * e.table_size;
            CompiledTemporalEngram {
                ngram_lens: e.ngram_lens.clone(),
                seeds: e.seeds.clone(),
                table_size: e.table_size,
                tables_rms: pre_rms_tables(&e.tables, rows, e.embed_dim),
                gate_bias: to_f32(&e.gate_bias),
                scale_per_head: (e.mem_scale / e.ngram_lens.len() as f64) as f32,
            }
        });
        let temporal_gdp = k.temporal_gdp.as_ref().map(|g| CompiledTemporalGdp {
            n_heads: g.n_heads,
            d_head: g.d_head,
            dim: g.n_heads * g.d_head,
            n_householder: g.n_householder,
            w_in: to_f32(&g.w_in),
            b_in: to_f32(&g.b_in),
            w_g: to_f32(&g.w_g),
            b_g: to_f32(&g.b_g),
            w_k: to_f32(&g.w_k),
            w_v: to_f32(&g.w_v),
            w_b: to_f32(&g.w_b),
            b_b: to_f32(&g.b_b),
            w_q: to_f32(&g.w_q),
            w_o: to_f32(&g.w_o),
            w_out: to_f32(&g.w_out),
            seq_scale: g.seq_scale as f32,
        });
        let cheby_kan = k.cheby_kan.as_ref().map(|c| CompiledChebyKan {
            w_t2: to_f32(&c.w_t2),
            w_t3: to_f32(&c.w_t3),
            scale: c.scale as f32,
        });
        let gbdt = k.gbdt.as_ref().map(|g| CompiledGbdt {
            depth: g.depth,
            trees: g
                .trees
                .iter()
                .map(|t| {
                    let mut feats = [0usize; 6];
                    let mut thrs = [0.0f32; 6];
                    for lv in 0..g.depth.min(6) {
                        feats[lv] = t.features[lv];
                        thrs[lv] = t.thresholds[lv] as f32;
                    }
                    CompiledObliviousTree {
                        features: feats,
                        thresholds: thrs,
                        leaf_logits: to_f32(&t.leaf_logits),
                    }
                })
                .collect(),
            weight: g.weight as f32,
            bias: [g.bias[0] as f32, g.bias[1] as f32, g.bias[2] as f32],
        });

        let has_skip = k.w_skip.len() == 3 * f && k.b_skip.len() == 3;
        let has_vol = !k.w_vol.is_empty() || !k.w_vol_skip.is_empty();
        Self {
            feat_dim: f,
            d_model: d,
            ffn_dim: k.ffn_dim,
            max_loops: k.max_loops,
            use_sym: k.sign_mask.len() == f,
            sign_mask: to_f32(&k.sign_mask),
            elastic_min_prob: k.elastic_min_prob,
            inv_temp: (1.0 / k.temperature.max(0.05)) as f32,
            w_in: to_f32(&k.w_in),
            b_in: to_f32(&k.b_in),
            ln_in_g: to_f32(&k.ln_in_g),
            ln_in_b: to_f32(&k.ln_in_b),
            engram,
            temporal_engram,
            temporal_gdp,
            cheby_kan,
            gbdt,
            loop_emb: to_f32(&k.loop_emb),
            w_reinject: to_f32(&k.w_reinject),
            ln_loop_g: to_f32(&k.ln_loop_g),
            ln_loop_b: to_f32(&k.ln_loop_b),
            w_ff1: to_f32(&k.w_ff1),
            b_ff1: to_f32(&k.b_ff1),
            w_ff2: to_f32(&k.w_ff2),
            b_ff2: to_f32(&k.b_ff2),
            w_seam: to_f32(&k.w_seam),
            b_seam: to_f32(&k.b_seam),
            ln_out_g: to_f32(&k.ln_out_g),
            ln_out_b: to_f32(&k.ln_out_b),
            w_out: to_f32(&k.w_out),
            b_out: [k.b_out[0] as f32, k.b_out[1] as f32, k.b_out[2] as f32],
            has_skip,
            w_skip: if has_skip {
                to_f32(&k.w_skip)
            } else {
                Vec::new()
            },
            b_skip: if has_skip {
                [k.b_skip[0] as f32, k.b_skip[1] as f32, k.b_skip[2] as f32]
            } else {
                [0.0; 3]
            },
            has_vol,
            w_vol: to_f32(&k.w_vol),
            b_vol: k.b_vol as f32,
            w_vol_skip: to_f32(&k.w_vol_skip),
        }
    }

    fn encode_base(
        &self,
        x: &[f32],
        seq: Option<&[[f32; SEQ_BAR_FEATURES]]>,
        h_out: &mut [f32],
        sc: &mut NexusScratch,
    ) -> f64 {
        let f = self.feat_dim;
        let d = self.d_model;
        for i in 0..d {
            let row = i * f;
            sc.pre[i] = self.b_in[i] + dot4_f32(&self.w_in[row..row + f], x);
        }
        if let Some(kan) = &self.cheby_kan {
            for j in 0..f {
                let u = (0.5 * x[j]).tanh();
                let u2 = u * u;
                sc.kan_t2[j] = 2.0 * u2 - 1.0;
                sc.kan_t3[j] = u * (4.0 * u2 - 3.0);
            }
            for i in 0..d {
                let row = i * f;
                let s = dot4_f32(&kan.w_t2[row..row + f], &sc.kan_t2[..f])
                    + dot4_f32(&kan.w_t3[row..row + f], &sc.kan_t3[..f]);
                sc.pre[i] += kan.scale * s;
            }
        }
        layer_norm_f32(&sc.pre[..d], &self.ln_in_g, &self.ln_in_b, &mut h_out[..d]);
        for v in &mut h_out[..d] {
            *v = silu_f32(*v);
        }

        let mut gate_sum = 0.0f64;
        let mut gate_cnt = 0usize;
        let inv_sqrt_d = 1.0 / (d as f32).sqrt();

        if let Some(eng) = &self.engram {
            rms_norm_f32(&h_out[..d], &mut sc.h_rms[..d]);
            let mut toks = [0u64; 8];
            let mut gs = 0.0f32;
            for (head, grp) in eng.groups.iter().enumerate() {
                let k = grp.len().min(toks.len());
                for (ti, &fi) in grp.iter().take(k).enumerate() {
                    toks[ti] = engram_quantize_bin(x.get(fi).copied().unwrap_or(0.0) as f64);
                }
                let slot = engram_hash(&toks[..k], eng.seeds[head], eng.table_size);
                let base = (head * eng.table_size + slot) * d;
                let e_row = &eng.tables_rms[base..base + d];
                let dot = dot4_f32(&sc.h_rms[..d], e_row);
                let g = sigmoid_f32(dot * inv_sqrt_d + eng.gate_bias[head]);
                gs += g;
                let w = g * eng.scale_per_head;
                for j in 0..d {
                    h_out[j] += w * e_row[j];
                }
            }
            gate_sum += (gs / eng.groups.len() as f32) as f64;
            gate_cnt += 1;
        }

        if let Some(s) = seq.filter(|s| !s.is_empty()) {
            if let Some(teng) = &self.temporal_engram {
                rms_norm_f32(&h_out[..d], &mut sc.h_rms[..d]);
                let mut toks = [0u64; 8];
                let mut gs = 0.0f32;
                let n = s.len();
                for (head, &ng_len) in teng.ngram_lens.iter().enumerate() {
                    let k = ng_len.clamp(1, toks.len()).min(n);
                    let off = n - k;
                    for ti in 0..k {
                        toks[ti] = bar_motif_token_f32(&s[off + ti]);
                    }
                    let slot = engram_hash(&toks[..k], teng.seeds[head], teng.table_size);
                    let base = (head * teng.table_size + slot) * d;
                    let e_row = &teng.tables_rms[base..base + d];
                    let dot = dot4_f32(&sc.h_rms[..d], e_row);
                    let g = sigmoid_f32(dot * inv_sqrt_d + teng.gate_bias[head]);
                    gs += g;
                    let w = g * teng.scale_per_head;
                    for j in 0..d {
                        h_out[j] += w * e_row[j];
                    }
                }
                gate_sum += (gs / teng.ngram_lens.len() as f32) as f64;
                gate_cnt += 1;
            }
            if let Some(gdp) = &self.temporal_gdp {
                let dim = gdp.dim;
                let nh = gdp.n_householder;
                let dh = gdp.d_head;
                let mat = dh * dh;
                let s_len = gdp.n_heads * mat;
                for v in &mut sc.gdp_s[..s_len] {
                    *v = 0.0;
                }
                let mut decay = [0.0f32; 16];
                let mut sk = [0.0f32; 16];
                let mut kn = [0.0f32; 16];
                let n_steps = s.len();
                for (step_idx, bar) in s.iter().enumerate() {
                    for i in 0..dim {
                        let row = i * SEQ_BAR_FEATURES;
                        let v = gdp.b_in[i] + dot4_f32(&gdp.w_in[row..row + SEQ_BAR_FEATURES], bar);
                        sc.gdp_u[i] = silu_f32(v);
                    }
                    for h in 0..gdp.n_heads {
                        let row = h * dim;
                        decay[h] = sigmoid_f32(
                            gdp.b_g[h] + dot4_f32(&gdp.w_g[row..row + dim], &sc.gdp_u[..dim]),
                        );
                        let s_base = h * mat;
                        let g = decay[h];
                        for idx in 0..mat {
                            sc.gdp_s[s_base + idx] *= g;
                        }
                    }
                    for br in 0..nh {
                        let kv_base = br * dim * dim;
                        for i in 0..dim {
                            let row = kv_base + i * dim;
                            sc.gdp_k[i] = dot4_f32(&gdp.w_k[row..row + dim], &sc.gdp_u[..dim]);
                            sc.gdp_v[i] = dot4_f32(&gdp.w_v[row..row + dim], &sc.gdp_u[..dim]);
                        }
                        let b_w_base = br * gdp.n_heads * dim;
                        let b_b_base = br * gdp.n_heads;
                        for h in 0..gdp.n_heads {
                            let b_row = b_w_base + h * dim;
                            let beta = 1.95
                                * sigmoid_f32(
                                    gdp.b_b[b_b_base + h]
                                        + dot4_f32(&gdp.w_b[b_row..b_row + dim], &sc.gdp_u[..dim]),
                                );
                            let v_off = h * dh;
                            let mut norm2 = 0.0f32;
                            for j in 0..dh {
                                let kv = sc.gdp_k[v_off + j];
                                norm2 += kv * kv;
                            }
                            let inv_n = 1.0 / norm2.sqrt().max(1e-8);
                            for j in 0..dh {
                                kn[j] = sc.gdp_k[v_off + j] * inv_n;
                            }
                            let s_base = h * mat;
                            for i in 0..dh {
                                let row = s_base + i * dh;
                                sk[i] = dot4_f32(&sc.gdp_s[row..row + dh], &kn[..dh]);
                            }
                            for i in 0..dh {
                                let delta = beta * (sc.gdp_v[v_off + i] - sk[i]);
                                let row = s_base + i * dh;
                                for j in 0..dh {
                                    sc.gdp_s[row + j] += delta * kn[j];
                                }
                            }
                        }
                    }
                    // Optimization: only compute Q/O readout on the final step!
                    if step_idx + 1 == n_steps {
                        for i in 0..dim {
                            let row = i * dim;
                            sc.gdp_q[i] = dot4_f32(&gdp.w_q[row..row + dim], &sc.gdp_u[..dim]);
                            sc.gdp_o[i] = dot4_f32(&gdp.w_o[row..row + dim], &sc.gdp_u[..dim]);
                        }
                        for h in 0..gdp.n_heads {
                            let v_off = h * dh;
                            let mut qn2 = 0.0f32;
                            for j in 0..dh {
                                let qv = sc.gdp_q[v_off + j];
                                qn2 += qv * qv;
                            }
                            let inv_qn = 1.0 / qn2.sqrt().max(1e-8);
                            for j in 0..dh {
                                kn[j] = sc.gdp_q[v_off + j] * inv_qn;
                            }
                            let s_base = h * mat;
                            for i in 0..dh {
                                let row = s_base + i * dh;
                                let dot = dot4_f32(&sc.gdp_s[row..row + dh], &kn[..dh]);
                                sc.gdp_y[v_off + i] = silu_f32(sc.gdp_o[v_off + i]) * dot;
                            }
                        }
                    }
                }
                for i in 0..d {
                    let row = i * dim;
                    h_out[i] +=
                        gdp.seq_scale * dot4_f32(&gdp.w_out[row..row + dim], &sc.gdp_y[..dim]);
                }
            }
        }

        if gate_cnt > 0 {
            gate_sum / gate_cnt as f64
        } else {
            0.0
        }
    }

    fn step_loop(&self, h: &[f32], h0: &[f32], k: usize, out: &mut [f32], sc: &mut NexusScratch) {
        let d = self.d_model;
        let ff = self.ffn_dim;
        let emb_base = k * d;
        for i in 0..d {
            let row = i * d;
            sc.pre[i] = h[i]
                + dot4_f32(&self.w_reinject[row..row + d], &h0[..d])
                + self.loop_emb[emb_base + i];
        }
        layer_norm_f32(
            &sc.pre[..d],
            &self.ln_loop_g,
            &self.ln_loop_b,
            &mut sc.u_loop[..d],
        );
        for i in 0..ff {
            let row = i * d;
            let r = (self.b_ff1[i] + dot4_f32(&self.w_ff1[row..row + d], &sc.u_loop[..d])).max(0.0);
            sc.hid[i] = r * r;
        }
        for i in 0..d {
            let row = i * ff;
            sc.delta[i] = self.b_ff2[i] + dot4_f32(&self.w_ff2[row..row + ff], &sc.hid[..ff]);
        }
        let two_d = 2 * d;
        for i in 0..d {
            let row = i * two_d;
            let s = self.b_seam[i]
                + dot4_f32(&self.w_seam[row..row + d], &h[..d])
                + dot4_f32(&self.w_seam[row + d..row + two_d], &h0[..d]);
            out[i] = h[i] + sigmoid_f32(s) * sc.delta[i];
        }
    }

    fn readout(&self, h: &[f32], x: &[f32], sc: &mut NexusScratch) -> ([f32; 3], f32) {
        let d = self.d_model;
        let f = self.feat_dim;
        layer_norm_f32(&h[..d], &self.ln_out_g, &self.ln_out_b, &mut sc.hn_out[..d]);
        let mut z = [0.0f32; 3];
        for c in 0..3 {
            let mut s = self.b_out[c] + dot4_f32(&self.w_out[c * d..(c + 1) * d], &sc.hn_out[..d]);
            if self.has_skip {
                s += self.b_skip[c] + dot4_f32(&self.w_skip[c * f..(c + 1) * f], x);
            }
            z[c] = s;
        }
        if let Some(gbdt) = &self.gbdt {
            let mut gz = gbdt.bias;
            let depth = gbdt.depth;
            for tree in &gbdt.trees {
                let mut idx = 0usize;
                for lv in 0..depth {
                    idx = (idx << 1) | usize::from(x[tree.features[lv]] > tree.thresholds[lv]);
                }
                let base = idx * 3;
                gz[0] += tree.leaf_logits[base];
                gz[1] += tree.leaf_logits[base + 1];
                gz[2] += tree.leaf_logits[base + 2];
            }
            z[0] += gbdt.weight * gz[0];
            z[1] += gbdt.weight * gz[1];
            z[2] += gbdt.weight * gz[2];
        }
        let pred_vol = if self.has_vol {
            let mut v = self.b_vol;
            if self.w_vol.len() == d {
                v += dot4_f32(&self.w_vol, &sc.hn_out[..d]);
            }
            if self.w_vol_skip.len() == f {
                v += dot4_f32(&self.w_vol_skip, x);
            }
            softplus_f32(v)
        } else {
            0.0
        };
        (z, pred_vol)
    }

    fn predict_one(&self, has_seq: bool, sc: &mut NexusScratch) -> NexusOutput {
        let f = self.feat_dim;
        let d = self.d_model;
        let use_sym = self.use_sym;

        // Avoid borrowing `sc` twice by splitting local slices via index ranges or copying tiny f32 slices.
        let x_p: [f32; 64] = {
            let mut buf = [0.0f32; 64];
            let n = f.min(64);
            buf[..n].copy_from_slice(&sc.x_f32[..n]);
            buf
        };
        let x_n: [f32; 64] = if use_sym {
            let mut buf = [0.0f32; 64];
            let n = f.min(64);
            for j in 0..n {
                buf[j] = sc.x_f32[j] * self.sign_mask[j];
            }
            buf
        } else {
            [0.0f32; 64]
        };

        let mut h0_p = [0.0f32; 64];
        let mut h1_p = [0.0f32; 64];
        let mut h0_n = [0.0f32; 64];
        let mut h1_n = [0.0f32; 64];

        let seq_p_copy: Option<[[f32; SEQ_BAR_FEATURES]; 16]>;
        let seq_n_copy: Option<[[f32; SEQ_BAR_FEATURES]; 16]>;
        let seq_len = if has_seq { sc.seq_f32.len().min(16) } else { 0 };
        if seq_len > 0 {
            let mut sp = [[0.0f32; SEQ_BAR_FEATURES]; 16];
            sp[..seq_len].copy_from_slice(&sc.seq_f32[..seq_len]);
            seq_p_copy = Some(sp);
            if use_sym {
                let mut sn = [[0.0f32; SEQ_BAR_FEATURES]; 16];
                for t in 0..seq_len {
                    for j in 0..SEQ_BAR_FEATURES {
                        sn[t][j] = sp[t][j] * (SEQ_BAR_SIGN_MASK[j] as f32);
                    }
                }
                seq_n_copy = Some(sn);
            } else {
                seq_n_copy = None;
            }
        } else {
            seq_p_copy = None;
            seq_n_copy = None;
        }

        let sp_slice = seq_p_copy.as_ref().map(|a| &a[..seq_len]);
        let sn_slice = seq_n_copy.as_ref().map(|a| &a[..seq_len]);

        let g_p = self.encode_base(&x_p[..f], sp_slice, &mut h0_p[..d], sc);
        self.step_loop(&h0_p[..d], &h0_p[..d], 0, &mut h1_p[..d], sc);
        let (z1_p, v1_p) = self.readout(&h1_p[..d], &x_p[..f], sc);

        let (z1, v1, g_mean) = if use_sym {
            let g_n = self.encode_base(&x_n[..f], sn_slice, &mut h0_n[..d], sc);
            self.step_loop(&h0_n[..d], &h0_n[..d], 0, &mut h1_n[..d], sc);
            let (z1_n, v1_n) = self.readout(&h1_n[..d], &x_n[..f], sc);
            (
                [
                    0.5 * (z1_p[0] + z1_n[1]),
                    0.5 * (z1_p[1] + z1_n[0]),
                    0.5 * (z1_p[2] + z1_n[2]),
                ],
                0.5 * (v1_p + v1_n),
                0.5 * (g_p + g_n),
            )
        } else {
            (z1_p, v1_p, g_p)
        };

        let inv_t = self.inv_temp;
        let p1 = softmax3_f32([z1[0] * inv_t, z1[1] * inv_t, z1[2] * inv_t]);
        let dir_top1 = p1[0].max(p1[1]);

        let (probs, pred_vol, loops_used, state) =
            if self.max_loops <= 1 || dir_top1 < self.elastic_min_prob {
                (p1, v1 as f64, 1, ControlState::FastExitK1)
            } else {
                let mut cur_p = h1_p;
                let mut nxt_p = [0.0f32; 64];
                for k in 1..self.max_loops {
                    self.step_loop(&cur_p[..d], &h0_p[..d], k, &mut nxt_p[..d], sc);
                    cur_p[..d].copy_from_slice(&nxt_p[..d]);
                }
                let (zk_p, vk_p) = self.readout(&cur_p[..d], &x_p[..f], sc);
                let (zk, vk) = if use_sym {
                    let mut cur_n = h1_n;
                    let mut nxt_n = [0.0f32; 64];
                    for k in 1..self.max_loops {
                        self.step_loop(&cur_n[..d], &h0_n[..d], k, &mut nxt_n[..d], sc);
                        cur_n[..d].copy_from_slice(&nxt_n[..d]);
                    }
                    let (zk_n, vk_n) = self.readout(&cur_n[..d], &x_n[..f], sc);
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
                    softmax3_f32([zk[0] * inv_t, zk[1] * inv_t, zk[2] * inv_t]),
                    vk as f64,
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

impl CompiledNexusKernel {
    /// Compile any valid [`NexusKernel`] (including multi-seed ensemble) into cache-packed `f32`.
    pub fn compile(kernel: &NexusKernel) -> Option<Self> {
        if !kernel.is_valid() || kernel.feat_dim > 64 || kernel.d_model > 64 {
            return None;
        }
        let mut members = Vec::with_capacity(1 + kernel.extra_members.len());
        members.push(CompiledMember::from_kernel(kernel));
        for m in &kernel.extra_members {
            if m.d_model > 64 {
                return None;
            }
            members.push(CompiledMember::from_kernel(m));
        }
        let max_d_model = members.iter().map(|m| m.d_model).max().unwrap_or(1);
        let max_ffn_dim = members.iter().map(|m| m.ffn_dim).max().unwrap_or(1);
        let max_gdp_dim = members
            .iter()
            .filter_map(|m| m.temporal_gdp.as_ref().map(|g| g.dim))
            .max()
            .unwrap_or(1);
        let max_gdp_state = members
            .iter()
            .filter_map(|m| {
                m.temporal_gdp
                    .as_ref()
                    .map(|g| g.n_heads * g.d_head * g.d_head)
            })
            .max()
            .unwrap_or(1);
        Some(Self {
            feat_dim: kernel.feat_dim,
            max_d_model,
            max_ffn_dim,
            max_gdp_dim,
            max_gdp_state,
            max_spread_to_vol: kernel.max_spread_to_vol,
            vol_in_log1p_scale: kernel.vol_in_log1p_scale,
            members,
        })
    }

    pub fn new_scratch(&self) -> NexusScratch {
        NexusScratch::new(self)
    }

    /// Zero-allocation elastic inference (`f32` SIMD-friendly hot path).
    pub fn predict_fast(
        &self,
        x_norm: &[f64],
        seq: Option<&[[f64; SEQ_BAR_FEATURES]]>,
        spread_in_scale: Option<f64>,
        sc: &mut NexusScratch,
    ) -> NexusOutput {
        if x_norm.len() != self.feat_dim || self.members.is_empty() {
            return NexusOutput {
                probs: [1.0 / 3.0; 3],
                pred_vol: 0.0,
                loops_used: 0,
                engram_gate_mean: 0.0,
                state: ControlState::FastExitK1,
            };
        }
        for j in 0..self.feat_dim {
            sc.x_f32[j] = x_norm[j] as f32;
        }
        sc.seq_f32.clear();
        let has_seq = if let Some(s) = seq.filter(|s| !s.is_empty()) {
            let start = s.len().saturating_sub(16);
            for bar in &s[start..] {
                sc.seq_f32.push([
                    bar[0] as f32,
                    bar[1] as f32,
                    bar[2] as f32,
                    bar[3] as f32,
                    bar[4] as f32,
                    bar[5] as f32,
                ]);
            }
            true
        } else {
            false
        };

        let mut p_sum = [0.0f64; 3];
        let mut v_sum = 0.0f64;
        let mut g_sum = 0.0f64;
        let mut max_loops = 1usize;
        let mut any_deep = false;
        for m in &self.members {
            let mo = m.predict_one(has_seq, sc);
            p_sum[0] += mo.probs[0];
            p_sum[1] += mo.probs[1];
            p_sum[2] += mo.probs[2];
            v_sum += mo.pred_vol;
            g_sum += mo.engram_gate_mean;
            max_loops = max_loops.max(mo.loops_used);
            any_deep |= mo.state == ControlState::DeepRefined;
        }
        let n = self.members.len() as f64;
        let mut out = NexusOutput {
            probs: [p_sum[0] / n, p_sum[1] / n, p_sum[2] / n],
            pred_vol: v_sum / n,
            loops_used: max_loops,
            engram_gate_mean: g_sum / n,
            state: if any_deep {
                ControlState::DeepRefined
            } else {
                ControlState::FastExitK1
            },
        };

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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nexus_kernel::{
        ChebyKanLayer, EngramMemory, ObliviousGbdt, ObliviousTree, TemporalEngram,
        TemporalGdpEncoder, TitansOnlineMemory, fractional_diff_last, levy_area_lead_lag,
    };

    #[test]
    fn compiled_f32_kernel_matches_f64_with_chebykan_and_gbdt() {
        let f = 8;
        let d = 8;
        let ff = 16;
        let k = 4;
        let n_heads = 2;
        let d_head = 2;
        let dim = n_heads * d_head;
        let kernel = NexusKernel {
            feat_dim: f,
            d_model: d,
            ffn_dim: ff,
            max_loops: k,
            sign_mask: vec![-1.0, -1.0, 1.0, -1.0, 1.0, 1.0, -1.0, 1.0],
            elastic_min_prob: 0.34,
            max_spread_to_vol: 0.5,
            temperature: 1.25,
            vol_in_log1p_scale: true,
            w_in: (0..d * f).map(|i| ((i % 7) as f64 - 3.0) * 0.07).collect(),
            b_in: vec![0.02; d],
            ln_in_g: vec![1.0; d],
            ln_in_b: vec![0.0; d],
            engram: Some(EngramMemory {
                groups: vec![vec![0, 1, 2], vec![3, 4, 5]],
                seeds: vec![131, 257],
                table_size: 16,
                embed_dim: d,
                tables: (0..2 * 16 * d)
                    .map(|i| ((i % 9) as f64 - 4.0) * 0.04)
                    .collect(),
                gate_bias: vec![0.1, -0.1],
                mem_scale: 0.9,
            }),
            temporal_engram: Some(TemporalEngram {
                ngram_lens: vec![2, 3],
                seeds: vec![313, 617],
                table_size: 16,
                embed_dim: d,
                tables: (0..2 * 16 * d)
                    .map(|i| ((i % 7) as f64 - 3.0) * 0.05)
                    .collect(),
                gate_bias: vec![-0.2, 0.0],
                mem_scale: 0.8,
            }),
            temporal_gdp: Some(TemporalGdpEncoder {
                seq_feat_dim: SEQ_BAR_FEATURES,
                n_heads,
                d_head,
                n_householder: 2,
                w_in: (0..dim * SEQ_BAR_FEATURES)
                    .map(|i| ((i % 5) as f64 - 2.0) * 0.08)
                    .collect(),
                b_in: vec![0.01; dim],
                w_g: vec![0.04; n_heads * dim],
                b_g: vec![1.4; n_heads],
                w_k: (0..2 * dim * dim)
                    .map(|i| ((i % 7) as f64 - 3.0) * 0.06)
                    .collect(),
                w_v: (0..2 * dim * dim)
                    .map(|i| ((i % 5) as f64 - 2.0) * 0.06)
                    .collect(),
                w_b: vec![0.03; 2 * n_heads * dim],
                b_b: vec![0.1; 2 * n_heads],
                w_q: (0..dim * dim)
                    .map(|i| ((i % 3) as f64 - 1.0) * 0.09)
                    .collect(),
                w_o: vec![0.12; dim * dim],
                w_out: (0..d * dim)
                    .map(|i| ((i % 5) as f64 - 2.0) * 0.07)
                    .collect(),
                seq_scale: 0.5,
            }),
            cheby_kan: Some(ChebyKanLayer {
                feat_dim: f,
                d_model: d,
                w_t2: (0..d * f).map(|i| ((i % 5) as f64 - 2.0) * 0.05).collect(),
                w_t3: (0..d * f).map(|i| ((i % 7) as f64 - 3.0) * 0.04).collect(),
                scale: 0.4,
            }),
            gbdt: Some(ObliviousGbdt {
                feat_dim: f,
                depth: 3,
                trees: vec![ObliviousTree {
                    features: vec![0, 2, 6],
                    thresholds: vec![0.1, 0.2, -0.3],
                    leaf_logits: (0..8 * 3).map(|i| ((i % 5) as f64 - 2.0) * 0.08).collect(),
                }],
                weight: 0.5,
                bias: [0.0, 0.0, 0.05],
            }),
            loop_emb: (0..k * d).map(|i| (i as f64) * 0.01).collect(),
            w_reinject: vec![0.04; d * d],
            ln_loop_g: vec![1.0; d],
            ln_loop_b: vec![0.0; d],
            w_ff1: (0..ff * d).map(|i| ((i % 9) as f64 - 4.0) * 0.04).collect(),
            b_ff1: vec![0.0; ff],
            w_ff2: (0..d * ff).map(|i| ((i % 7) as f64 - 3.0) * 0.04).collect(),
            b_ff2: vec![0.0; d],
            w_seam: vec![0.02; d * (2 * d)],
            b_seam: vec![-0.4; d],
            ln_out_g: vec![1.0; d],
            ln_out_b: vec![0.0; d],
            w_out: (0..3 * d).map(|i| ((i % 5) as f64 - 2.0) * 0.09).collect(),
            b_out: vec![0.15, -0.1, -0.05],
            w_skip: (0..3 * f).map(|i| ((i % 7) as f64 - 3.0) * 0.06).collect(),
            b_skip: vec![0.0; 3],
            w_vol: vec![0.15; d],
            b_vol: 0.45,
            w_vol_skip: vec![0.0, 0.0, 0.2, 0.0, 0.15, 0.1, 0.0, 0.05],
            extra_members: Vec::new(),
        };
        assert!(kernel.is_valid());

        let compiled = CompiledNexusKernel::compile(&kernel).expect("compile");
        let mut scratch = compiled.new_scratch();
        let x = [1.1, -0.7, 0.6, 0.8, 1.2, -0.3, 0.9, 0.4];
        let seq = [
            [0.4, 0.3, 0.2, -0.1, 0.3, 0.2],
            [-0.2, -0.1, -0.1, 0.2, 0.4, -0.1],
            [0.8, 0.6, 0.3, 0.1, 0.5, 0.3],
        ];
        let o64 = kernel.predict_elastic_with_seq(&x, Some(&seq), Some(0.05));
        let o32 = compiled.predict_fast(&x, Some(&seq), Some(0.05), &mut scratch);
        assert_eq!(o64.state, o32.state);
        assert_eq!(o64.loops_used, o32.loops_used);
        for c in 0..3 {
            assert!(
                (o64.probs[c] - o32.probs[c]).abs() < 2e-4,
                "class {c}: f64={} f32={}",
                o64.probs[c],
                o32.probs[c]
            );
        }
        assert!((o64.pred_vol - o32.pred_vol).abs() < 5e-4);

        // Verify exact Bid/Ask symmetry holds with ChebyKAN + ObliviousGBDT too!
        let x_flip: Vec<f64> = x
            .iter()
            .zip(&kernel.sign_mask)
            .map(|(a, b)| a * b)
            .collect();
        let seq_flip: Vec<[f64; SEQ_BAR_FEATURES]> = seq
            .iter()
            .map(|b| {
                [
                    b[0] * SEQ_BAR_SIGN_MASK[0],
                    b[1] * SEQ_BAR_SIGN_MASK[1],
                    b[2] * SEQ_BAR_SIGN_MASK[2],
                    b[3] * SEQ_BAR_SIGN_MASK[3],
                    b[4] * SEQ_BAR_SIGN_MASK[4],
                    b[5] * SEQ_BAR_SIGN_MASK[5],
                ]
            })
            .collect();
        let o32_flip = compiled.predict_fast(&x_flip, Some(&seq_flip), Some(0.05), &mut scratch);
        assert!((o32.probs[0] - o32_flip.probs[1]).abs() < 1e-6);
        assert!((o32.probs[1] - o32_flip.probs[0]).abs() < 1e-6);
    }

    #[test]
    fn rough_path_levy_area_detects_exact_lead_lag_direction() {
        // X moves up first (t=0..2), Y follows 1 bar later (t=1..3) -> positive Levy Area!
        let dx = [1.0, 1.0, 0.0, 0.0];
        let dy = [0.0, 1.0, 1.0, 0.0];
        let area_xy = levy_area_lead_lag(&dx, &dy);
        let area_yx = levy_area_lead_lag(&dy, &dx);
        assert!(area_xy > 0.3, "expected X leads Y > 0, got {area_xy}");
        assert!(
            (area_xy + area_yx).abs() < 1e-12,
            "Levy area must be anti-symmetric"
        );
    }

    #[test]
    fn fractional_diff_and_titans_memory_work_causally() {
        let prices: Vec<f64> = (0..32).map(|i| (100.0 + i as f64 * 0.8).ln()).collect();
        let fd = fractional_diff_last(&prices, 0.4, 16);
        assert!(fd.is_finite() && fd > 0.0);

        let mut titans = TitansOnlineMemory::new(4);
        let x = [1.0, 0.5, -0.5, 0.2];
        assert_eq!(titans.predict_shift(&x), [0.0; 3]);
        for _ in 0..10 {
            titans.observe_realized(&x, [0.3, 0.3, 0.4], 0);
        }
        let s = titans.predict_shift(&x);
        assert!(s[0] > 0.05 && s[0] > s[1]);
        assert!(s[0] <= titans.max_logit_shift + 1e-9);
    }
}
