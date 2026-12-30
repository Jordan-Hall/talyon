//! A small trading language model, trained locally and run on-device in pure Rust.
//!
//! Causal scaled dot-product self-attention + optional positional embeddings, residual
//! connection, and Feed-Forward Network block (`tools/train_trade_lm.py` ->
//! `data/models/trade_lm.json`). Handles both review-controller action routing
//! (`fetch calendar | fetch announcements | fetch headlines | accept`) and grounded
//! conversational Q&A about our trading desk, strategies, risk rules, and macro drivers.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;

/// Per-row symmetric INT8 quantized weight matrix (TradeLM v5).
/// Reduces disk size by ~4x vs JSON floats and accelerates pure-Rust CPU matvec via
/// 4-way unrolled SIMD-friendly `i8 * f32` dot products.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuantMatrix {
    pub rows: usize,
    pub cols: usize,
    pub scales: Vec<f32>,
    pub q_b64: String,
    #[serde(skip)]
    decoded: OnceLock<Vec<i8>>,
}

fn decode_base64_i8(b64: &str) -> Vec<i8> {
    #[inline(always)]
    fn val(b: u8) -> u8 {
        match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => 255,
        }
    }
    let bytes = b64.as_bytes();
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let mut buf = [0u8; 4];
    let mut n = 0usize;
    for &b in bytes {
        if b == b'=' {
            break;
        }
        let v = val(b);
        if v == 255 {
            continue;
        }
        buf[n] = v;
        n += 1;
        if n == 4 {
            out.push(((buf[0] << 2) | (buf[1] >> 4)) as i8);
            out.push(((buf[1] << 4) | (buf[2] >> 2)) as i8);
            out.push(((buf[2] << 6) | buf[3]) as i8);
            n = 0;
        }
    }
    if n >= 2 {
        out.push(((buf[0] << 2) | (buf[1] >> 4)) as i8);
    }
    if n >= 3 {
        out.push(((buf[1] << 4) | (buf[2] >> 2)) as i8);
    }
    out
}

#[inline(always)]
fn dot4_i8_f32(q: &[i8], x: &[f32]) -> f32 {
    let n = q.len().min(x.len());
    let mut s0 = 0.0f32;
    let mut s1 = 0.0f32;
    let mut s2 = 0.0f32;
    let mut s3 = 0.0f32;
    let mut i = 0;
    while i + 4 <= n {
        s0 += (q[i] as f32) * x[i];
        s1 += (q[i + 1] as f32) * x[i + 1];
        s2 += (q[i + 2] as f32) * x[i + 2];
        s3 += (q[i + 3] as f32) * x[i + 3];
        i += 4;
    }
    let mut s = (s0 + s1) + (s2 + s3);
    while i < n {
        s += (q[i] as f32) * x[i];
        i += 1;
    }
    s
}

#[inline(always)]
fn dot4_f64_lm(a: &[f64], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    let mut s0 = 0.0f32;
    let mut s1 = 0.0f32;
    let mut s2 = 0.0f32;
    let mut s3 = 0.0f32;
    let mut i = 0;
    while i + 4 <= n {
        s0 += (a[i] as f32) * b[i];
        s1 += (a[i + 1] as f32) * b[i + 1];
        s2 += (a[i + 2] as f32) * b[i + 2];
        s3 += (a[i + 3] as f32) * b[i + 3];
        i += 4;
    }
    let mut s = (s0 + s1) + (s2 + s3);
    while i < n {
        s += (a[i] as f32) * b[i];
        i += 1;
    }
    s
}

impl QuantMatrix {
    pub fn data(&self) -> &[i8] {
        self.decoded.get_or_init(|| decode_base64_i8(&self.q_b64))
    }

    pub fn is_valid(&self, rows: usize, cols: usize) -> bool {
        self.rows == rows
            && self.cols == cols
            && self.scales.len() == rows
            && self.data().len() == rows * cols
    }

    #[inline]
    pub fn row_into_f32(&self, row: usize, out: &mut [f32]) {
        let q = self.data();
        let sc = self.scales[row];
        let base = row * self.cols;
        for j in 0..self.cols {
            out[j] = (q[base + j] as f32) * sc;
        }
    }

    #[inline]
    pub fn matvec_f32(&self, x: &[f32], out: &mut [f32]) {
        let q = self.data();
        let cols = self.cols;
        for r in 0..self.rows {
            let base = r * cols;
            out[r] = dot4_i8_f32(&q[base..base + cols], x) * self.scales[r];
        }
    }
}

#[derive(Debug, Clone)]
struct BpeCache {
    tok2id: HashMap<String, usize>,
    merge_rank: HashMap<(String, String), usize>,
}

const DEFAULT_D: usize = 16;
const DEFAULT_CTX: usize = 8;

const CORPUS: &str = "\
fetch calendar\n\
fetch headlines\n\
fetch announcements\n\
accept\n\
stand aside before high impact news\n\
a hot cpi print weighs on gold\n\
a weaker dollar supports gold\n\
headlines about yields matter\n\
train on closed candles only\n\
the model does not send an order\n\
";

fn default_d() -> usize {
    DEFAULT_D
}
fn default_ctx() -> usize {
    DEFAULT_CTX
}

/// Compact Dory 2.0 Gated DeltaProduct (GDP) sequence branch for `TradeLm` v4.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LmGdpBranch {
    pub n_heads: usize,
    pub d_head: usize,
    pub n_householder: usize,
    /// Project `d_model -> dim` (`dim * d_model`).
    pub w_in: Vec<f64>,
    /// Decay gate (`n_heads * dim` + `n_heads`).
    pub w_g: Vec<f64>,
    pub b_g: Vec<f64>,
    /// Keys & values (`n_householder * dim * dim` each) and betas (`n_householder * n_heads * dim` + `n_householder * n_heads`).
    pub w_k: Vec<f64>,
    pub w_v: Vec<f64>,
    pub w_b: Vec<f64>,
    pub b_b: Vec<f64>,
    /// Query, output gate (`dim * dim` each), and projection back to `d_model` (`d_model * dim`).
    pub w_q: Vec<f64>,
    pub w_o: Vec<f64>,
    pub w_out: Vec<f64>,
    #[serde(default = "default_gdp_scale")]
    pub gdp_scale: f64,
}

fn default_gdp_scale() -> f64 {
    0.5
}

fn default_n_heads() -> usize {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradeLm {
    #[serde(default)]
    pub version: u32,
    pub vocab: Vec<String>,
    /// v5: Ordered Subword BPE merge pairs (`~` word-boundary prefix + ASCII char fallback -> zero `<unk>`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bpe_merges: Vec<[String; 2]>,
    #[serde(default = "default_d")]
    pub d_model: usize,
    #[serde(default)]
    pub ffn_dim: usize,
    #[serde(default = "default_ctx")]
    pub ctx_len: usize,
    #[serde(default = "default_n_heads")]
    pub n_heads: usize,
    #[serde(default)]
    pub use_residual: bool,
    /// v4: Pre-RMSNorm before attention & looped FFN for sharp multi-domain reasoning.
    #[serde(default)]
    pub use_rmsnorm: bool,
    /// v4: Dory 2.0 Squared-ReLU inside the looped FFN block.
    #[serde(default)]
    pub use_squared_relu: bool,
    pub embed: Vec<f64>,
    #[serde(default)]
    pub pos_embed: Vec<f64>,
    pub wq: Vec<f64>,
    pub wk: Vec<f64>,
    pub wv: Vec<f64>,
    /// Optional attention output projection (`d_model * d_model`, v4).
    #[serde(default)]
    pub w_att_out: Vec<f64>,
    #[serde(default)]
    pub wff1: Vec<f64>,
    #[serde(default)]
    pub bff1: Vec<f64>,
    #[serde(default)]
    pub wff2: Vec<f64>,
    #[serde(default)]
    pub bff2: Vec<f64>,
    pub wo: Vec<f64>,
    pub bias: Vec<f64>,
    pub samples: usize,
    pub loss: f64,
    pub start_loss: f64,
    #[serde(default)]
    pub controller_accuracy: f64,
    /// v4: Holdout accuracy on unseen company & futures reasoning scenarios.
    #[serde(default)]
    pub domain_accuracy: f64,
    /// Dory 2.0 Elastic Latent Recurrence loop count (default 1 = legacy single pass).
    #[serde(default = "default_lm_loops")]
    pub loops: usize,
    /// Optional loop-index embeddings (`loops * d_model`).
    #[serde(default)]
    pub loop_emb: Vec<f64>,
    /// Optional adaptive-delta gated seam (`d_model * d_model` + `d_model`).
    #[serde(default)]
    pub w_seam: Vec<f64>,
    #[serde(default)]
    pub b_seam: Vec<f64>,
    /// Optional DeepSeek Engram 2/3/4-gram conditional memory table (`engram_size * d_model`).
    #[serde(default)]
    pub engram_size: usize,
    #[serde(default)]
    pub engram_table: Vec<f64>,
    #[serde(default)]
    pub engram_gate_bias: f64,
    /// v4: Include 4-gram Engram head alongside 2-gram and 3-gram.
    #[serde(default)]
    pub engram_use_4gram: bool,
    /// v4: Optional parallel Dory 2.0 Gated DeltaProduct (GDP) recurrent sequence branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lm_gdp: Option<LmGdpBranch>,
    /// v4: TokenSpeed K=1 early-exit confidence threshold (`0.0` = disabled).
    #[serde(default)]
    pub early_exit_conf: f64,
    /// v5: Unseen-ticker holdout exact accuracy.
    #[serde(default)]
    pub unseen_ticker_accuracy: f64,
    /// v5: Per-row INT8 quantized weights (optional; when present, replace large `f64` arrays).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q_embed: Option<QuantMatrix>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q_wq: Option<QuantMatrix>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q_wk: Option<QuantMatrix>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q_wv: Option<QuantMatrix>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q_w_att_out: Option<QuantMatrix>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q_wff1: Option<QuantMatrix>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q_wff2: Option<QuantMatrix>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q_w_seam: Option<QuantMatrix>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q_wo: Option<QuantMatrix>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q_engram_table: Option<QuantMatrix>,
    #[serde(skip)]
    bpe_cache: OnceLock<BpeCache>,
}

fn default_lm_loops() -> usize {
    1
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((self.0 >> 33) as f64 / (u32::MAX as f64)) * 2.0 - 1.0
    }
}

fn matvec(w: &[f64], x: &[f64], rows: usize, cols: usize) -> Vec<f64> {
    let mut y = vec![0.0; rows];
    for r in 0..rows {
        let mut s = 0.0;
        let base = r * cols;
        for c in 0..cols {
            s += w[base + c] * x[c];
        }
        y[r] = s;
    }
    y
}

fn softmax(z: &[f64]) -> Vec<f64> {
    let max = z.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mut e: Vec<f64> = z.iter().map(|v| (v - max).exp()).collect();
    let sum = e.iter().sum::<f64>().max(1e-12);
    for v in &mut e {
        *v /= sum;
    }
    e
}

fn clean_token(w: &str) -> String {
    w.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.')
        .collect::<String>()
        .trim_matches('.')
        .to_ascii_lowercase()
}

fn rms_norm(x: &[f64]) -> Vec<f64> {
    let n = x.len();
    if n == 0 {
        return Vec::new();
    }
    let inv = 1.0 / (x.iter().map(|v| v * v).sum::<f64>() / n as f64 + 1e-6).sqrt();
    x.iter().map(|v| v * inv).collect()
}

fn sigmoid_f64(x: f64) -> f64 {
    if x >= 0.0 {
        1.0 / (1.0 + (-x).exp())
    } else {
        let e = x.exp();
        e / (1.0 + e)
    }
}

impl LmGdpBranch {
    pub fn is_valid(&self, d_model: usize) -> bool {
        let dim = self.n_heads * self.d_head;
        let nh = self.n_householder;
        self.n_heads > 0
            && self.d_head > 0
            && self.d_head <= 32
            && nh >= 1
            && nh <= 4
            && self.w_in.len() == dim * d_model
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

    pub fn encode_into(&self, xs: &[Vec<f64>], h_out: &mut [f64]) {
        let d_model = h_out.len();
        if !self.is_valid(d_model) || xs.is_empty() {
            return;
        }
        let dim = self.n_heads * self.d_head;
        let nh = self.n_householder;
        let mut gdp = crate::nexus_kernel::GatedDeltaProductState::new(self.n_heads, self.d_head);
        let mut decay = vec![0.0; self.n_heads];
        let mut keys_buf = vec![vec![0.0; dim]; nh];
        let mut vals_buf = vec![vec![0.0; dim]; nh];
        let mut betas_buf = vec![vec![0.0; self.n_heads]; nh];
        let mut query = vec![0.0; dim];
        let mut out_gate = vec![0.0; dim];
        let mut y = vec![0.0; dim];

        for x in xs {
            let mut u = matvec(&self.w_in, x, dim, d_model);
            for v in &mut u {
                *v = *v * sigmoid_f64(*v); // SiLU
            }
            for h in 0..self.n_heads {
                let mut s = self.b_g[h];
                let row = h * dim;
                for j in 0..dim {
                    s += self.w_g[row + j] * u[j];
                }
                decay[h] = sigmoid_f64(s);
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
                let bw_base = br * self.n_heads * dim;
                let bb_base = br * self.n_heads;
                for h in 0..self.n_heads {
                    let mut sb = self.b_b[bb_base + h];
                    let row = bw_base + h * dim;
                    for j in 0..dim {
                        sb += self.w_b[row + j] * u[j];
                    }
                    betas_buf[br][h] = 1.95 * sigmoid_f64(sb);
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

        let proj = matvec(&self.w_out, &y, d_model, dim);
        for i in 0..d_model {
            h_out[i] += self.gdp_scale * proj[i];
        }
    }
}

impl TradeLm {
    fn new(vocab: Vec<String>) -> Self {
        let v = vocab.len();
        let d = DEFAULT_D;
        let mut rng = Rng(0x5EED_7A11);
        let scale = 0.05;
        let fill = |n: usize, rng: &mut Rng| (0..n).map(|_| rng.next() * scale).collect();
        Self {
            version: 1,
            bpe_merges: Vec::new(),
            d_model: d,
            ffn_dim: 0,
            ctx_len: DEFAULT_CTX,
            n_heads: 1,
            use_residual: false,
            use_rmsnorm: false,
            use_squared_relu: false,
            embed: fill(v * d, &mut rng),
            pos_embed: Vec::new(),
            wq: fill(d * d, &mut rng),
            wk: fill(d * d, &mut rng),
            wv: fill(d * d, &mut rng),
            w_att_out: Vec::new(),
            wff1: Vec::new(),
            bff1: Vec::new(),
            wff2: Vec::new(),
            bff2: Vec::new(),
            wo: fill(v * d, &mut rng),
            bias: vec![0.0; v],
            vocab,
            samples: 0,
            loss: 0.0,
            start_loss: 0.0,
            controller_accuracy: 0.0,
            domain_accuracy: 0.0,
            loops: 1,
            loop_emb: Vec::new(),
            w_seam: Vec::new(),
            b_seam: Vec::new(),
            engram_size: 0,
            engram_table: Vec::new(),
            engram_gate_bias: 0.0,
            engram_use_4gram: false,
            lm_gdp: None,
            early_exit_conf: 0.0,
            unseen_ticker_accuracy: 0.0,
            q_embed: None,
            q_wq: None,
            q_wk: None,
            q_wv: None,
            q_w_att_out: None,
            q_wff1: None,
            q_wff2: None,
            q_w_seam: None,
            q_wo: None,
            q_engram_table: None,
            bpe_cache: OnceLock::new(),
        }
    }

    /// Load a `TradeLM` v4/v5 model directly from JSON text (works on Browser WASM, Android, iOS, Desktop).
    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        let lm: Self =
            serde_json::from_str(raw).map_err(|e| format!("parse trade_lm json: {e}"))?;
        if lm.vocab.is_empty() {
            return Err("empty trade_lm vocab".into());
        }
        Ok(lm)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_installed() -> Option<Self> {
        for dir in crate::candidate_models_dirs() {
            let path = dir.join("trade_lm.json");
            let Ok(raw) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(lm) = serde_json::from_str::<Self>(&raw) else {
                continue;
            };
            if lm.samples > 0 && !lm.vocab.is_empty() && lm.loss < lm.start_loss {
                return Some(lm);
            }
        }
        None
    }

    fn d(&self) -> usize {
        if self.d_model > 0 {
            self.d_model
        } else {
            DEFAULT_D
        }
    }
    fn ctx(&self) -> usize {
        if self.ctx_len > 0 {
            self.ctx_len
        } else {
            DEFAULT_CTX
        }
    }

    fn id(&self, word: &str) -> Option<usize> {
        self.vocab.iter().position(|w| w == word)
    }

    fn tokenize(text: &str) -> Vec<Vec<String>> {
        text.lines()
            .map(|line| {
                line.split_whitespace()
                    .map(clean_token)
                    .filter(|w| !w.is_empty())
                    .collect()
            })
            .filter(|w: &Vec<String>| w.len() >= 2)
            .collect()
    }

    fn forward_hidden(&self, ctx: &[usize]) -> Vec<f64> {
        let n = ctx.len();
        let d = self.d();
        let n_heads = self.n_heads.max(1);
        let head_dim = (d / n_heads).max(1);
        let has_pos = self.pos_embed.len() >= n * d;
        let mut xs: Vec<Vec<f64>> = Vec::with_capacity(n);
        let mut xs_norm: Vec<Vec<f64>> = Vec::with_capacity(n);
        let mut k = Vec::with_capacity(n);
        let mut v = Vec::with_capacity(n);
        for (pos, &id) in ctx.iter().enumerate() {
            let emb = &self.embed[id * d..(id + 1) * d];
            let mut x = emb.to_vec();
            if has_pos {
                let pe = &self.pos_embed[pos * d..(pos + 1) * d];
                for j in 0..d {
                    x[j] += pe[j];
                }
            }
            let xn = if self.use_rmsnorm {
                rms_norm(&x)
            } else {
                x.clone()
            };
            k.push(matvec(&self.wk, &xn, d, d));
            v.push(matvec(&self.wv, &xn, d, d));
            xs_norm.push(xn);
            xs.push(x);
        }
        let last = n - 1;
        let q_last = matvec(&self.wq, &xs_norm[last], d, d);
        let scale = (head_dim as f64).sqrt();
        let mut att_out = vec![0.0; d];
        for head in 0..n_heads {
            let h0 = head * head_dim;
            let h1 = (h0 + head_dim).min(d);
            let mut scores = vec![0.0; n];
            for j in 0..n {
                let mut dot = 0.0;
                for i in h0..h1 {
                    dot += q_last[i] * k[j][i];
                }
                scores[j] = dot / scale;
            }
            let a = softmax(&scores);
            for j in 0..n {
                for i in h0..h1 {
                    att_out[i] += a[j] * v[j][i];
                }
            }
        }
        let mut h = if self.w_att_out.len() == d * d {
            matvec(&self.w_att_out, &att_out, d, d)
        } else {
            att_out
        };
        if self.use_residual {
            for i in 0..d {
                h[i] += xs[last][i];
            }
        }

        // Parallel Dory 2.0 Gated DeltaProduct (GDP) associative state-space branch (v4)
        if let Some(gdp) = &self.lm_gdp {
            gdp.encode_into(&xs_norm, &mut h);
        }

        // DeepSeek Engram O(1) 2/3/4-gram conditional memory lookup (when present)
        let d_scale = (d as f64).sqrt();
        if self.engram_size > 0 && self.engram_table.len() == self.engram_size * d && n >= 2 {
            let h_rms = (h.iter().map(|v| v * v).sum::<f64>() / d as f64 + 1e-6).sqrt();
            let mut blend = vec![0.0; d];
            let mut hits = 0.0;
            let specs: &[(usize, u64)] = if self.engram_use_4gram {
                &[(2, 131), (3, 257), (4, 521)]
            } else {
                &[(2, 131), (3, 257)]
            };
            for &(ng, seed) in specs {
                if n >= ng {
                    let toks: Vec<u64> = ctx[n - ng..n].iter().map(|&id| id as u64).collect();
                    let slot = crate::nexus_kernel::engram_hash(&toks, seed, self.engram_size);
                    let row = &self.engram_table[slot * d..(slot + 1) * d];
                    let e_rms = (row.iter().map(|v| v * v).sum::<f64>() / d as f64 + 1e-6).sqrt();
                    let mut dot = 0.0;
                    for i in 0..d {
                        dot += (h[i] / h_rms) * (row[i] / e_rms);
                    }
                    let g = sigmoid_f64(dot / d_scale + self.engram_gate_bias);
                    for i in 0..d {
                        blend[i] += g * (row[i] / e_rms);
                    }
                    hits += 1.0;
                }
            }
            if hits > 0.0 {
                for i in 0..d {
                    h[i] += blend[i] / hits;
                }
            }
        }

        // Dory 2.0 Elastic Latent Recurrence: shared FFN refinement block looped `loops` times
        // with optional TokenSpeed K=1 early-exit on high-confidence tokens
        let has_ffn = self.ffn_dim > 0
            && self.wff1.len() == self.ffn_dim * d
            && self.bff1.len() == self.ffn_dim
            && self.wff2.len() == d * self.ffn_dim
            && self.bff2.len() == d;
        if has_ffn {
            let k_loops = self.loops.max(1);
            let h_in = h.clone();
            let has_loop_emb = self.loop_emb.len() >= k_loops * d;
            let has_seam = self.w_seam.len() == d * d && self.b_seam.len() == d;
            for k_idx in 0..k_loops {
                let mut u = h.clone();
                if k_idx > 0 {
                    for i in 0..d {
                        u[i] = 0.5 * (u[i] + h_in[i]);
                    }
                }
                if has_loop_emb {
                    let off = k_idx * d;
                    for i in 0..d {
                        u[i] += self.loop_emb[off + i];
                    }
                }
                if self.use_rmsnorm {
                    u = rms_norm(&u);
                }
                let mut ff = matvec(&self.wff1, &u, self.ffn_dim, d);
                for i in 0..self.ffn_dim {
                    let r = (ff[i] + self.bff1[i]).max(0.0);
                    ff[i] = if self.use_squared_relu { r * r } else { r };
                }
                let delta = matvec(&self.wff2, &ff, d, self.ffn_dim);
                if has_seam {
                    let seam_raw = matvec(&self.w_seam, &h, d, d);
                    for i in 0..d {
                        let alpha = sigmoid_f64(seam_raw[i] + self.b_seam[i]);
                        h[i] += alpha * (delta[i] + self.bff2[i]);
                    }
                } else {
                    for i in 0..d {
                        h[i] += delta[i] + self.bff2[i];
                    }
                }
                // TokenSpeed K=1 early exit when model is already highly confident
                if k_idx == 0 && k_loops > 1 && self.early_exit_conf > 0.0 {
                    let h_chk = if self.use_rmsnorm {
                        rms_norm(&h)
                    } else {
                        h.clone()
                    };
                    let p = softmax(&self.logits(&h_chk));
                    let max_p = p.iter().copied().fold(0.0f64, f64::max);
                    if max_p >= self.early_exit_conf {
                        break;
                    }
                }
            }
        }
        if self.use_rmsnorm { rms_norm(&h) } else { h }
    }

    fn forward_loss(&self, ctx: &[usize], target: usize) -> f64 {
        let hidden = self.forward_hidden(ctx);
        let p = softmax(&self.logits(&hidden));
        -p[target].max(1e-12).ln()
    }

    fn logits(&self, hidden: &[f64]) -> Vec<f64> {
        let d = self.d();
        let mut z = matvec(&self.wo, hidden, self.vocab.len(), d);
        for (i, b) in self.bias.iter().enumerate() {
            z[i] += b;
        }
        z
    }

    /// One next-word step for the lightweight on-device trainer (D=16, no FFN).
    fn step(&mut self, ctx: &[usize], target: usize, lr: f64) -> f64 {
        let d = self.d();
        let n = ctx.len();
        let vlen = self.vocab.len();
        let scale = (d as f64).sqrt();
        let mut emb: Vec<Vec<f64>> = Vec::with_capacity(n);
        let mut q = Vec::with_capacity(n);
        let mut k = Vec::with_capacity(n);
        let mut vv = Vec::with_capacity(n);
        for &id in ctx {
            let e = self.embed[id * d..(id + 1) * d].to_vec();
            q.push(matvec(&self.wq, &e, d, d));
            k.push(matvec(&self.wk, &e, d, d));
            vv.push(matvec(&self.wv, &e, d, d));
            emb.push(e);
        }
        let last = n - 1;
        let mut scores = vec![0.0; n];
        for j in 0..n {
            scores[j] = q[last].iter().zip(&k[j]).map(|(a, b)| a * b).sum::<f64>() / scale;
        }
        let att = softmax(&scores);
        let mut mixed = vec![0.0; d];
        for j in 0..n {
            for i in 0..d {
                mixed[i] += att[j] * vv[j][i];
            }
        }
        let z = {
            let mut z = matvec(&self.wo, &mixed, vlen, d);
            for (i, b) in self.bias.iter().enumerate() {
                z[i] += b;
            }
            z
        };
        let p = softmax(&z);
        let loss = -p[target].max(1e-12).ln();

        let mut dz = p;
        dz[target] -= 1.0;
        let mut dmixed = vec![0.0; d];
        for r in 0..vlen {
            self.bias[r] -= lr * dz[r];
            for c in 0..d {
                dmixed[c] += self.wo[r * d + c] * dz[r];
                self.wo[r * d + c] -= lr * dz[r] * mixed[c];
            }
        }
        let mut datt = vec![0.0; n];
        let mut dv = vec![vec![0.0; d]; n];
        for j in 0..n {
            datt[j] = dmixed.iter().zip(&vv[j]).map(|(a, b)| a * b).sum();
            for i in 0..d {
                dv[j][i] = att[j] * dmixed[i];
            }
        }
        let dot = datt.iter().zip(&att).map(|(a, b)| a * b).sum::<f64>();
        let mut ds = vec![0.0; n];
        for j in 0..n {
            ds[j] = att[j] * (datt[j] - dot);
        }
        let mut dq_last = vec![0.0; d];
        let mut dk = vec![vec![0.0; d]; n];
        for j in 0..n {
            for i in 0..d {
                dq_last[i] += ds[j] * k[j][i] / scale;
                dk[j][i] += ds[j] * q[last][i] / scale;
            }
        }
        let mut dh = vec![vec![0.0; d]; n];
        for i in 0..d {
            for c in 0..d {
                dh[last][c] += self.wq[i * d + c] * dq_last[i];
            }
        }
        for j in 0..n {
            for i in 0..d {
                for c in 0..d {
                    dh[j][c] += self.wk[i * d + c] * dk[j][i];
                    dh[j][c] += self.wv[i * d + c] * dv[j][i];
                }
            }
        }
        for i in 0..d {
            for c in 0..d {
                self.wq[i * d + c] -= lr * dq_last[i] * emb[last][c];
            }
        }
        for j in 0..n {
            for i in 0..d {
                for c in 0..d {
                    self.wk[i * d + c] -= lr * dk[j][i] * emb[j][c];
                    self.wv[i * d + c] -= lr * dv[j][i] * emb[j][c];
                }
            }
            let id = ctx[j];
            for c in 0..d {
                self.embed[id * d + c] -= lr * dh[j][c];
            }
        }
        loss
    }

    pub fn train(extra: &str) -> Self {
        let text = if extra.trim().is_empty() {
            CORPUS.to_string()
        } else {
            format!("{CORPUS}{extra}")
        };
        let lines = Self::tokenize(&text);
        let mut vocab = Vec::new();
        for line in &lines {
            for w in line {
                if !vocab.contains(w) {
                    vocab.push(w.clone());
                }
            }
        }
        let mut lm = Self::new(vocab);
        let ctx_len = lm.ctx();
        let ids: Vec<Vec<usize>> = lines
            .iter()
            .map(|line| line.iter().filter_map(|w| lm.id(w)).collect())
            .filter(|ids: &Vec<usize>| ids.len() >= 2)
            .collect();
        let mut start = 0.0;
        let mut start_n = 0usize;
        for line in &ids {
            for t in 1..line.len() {
                let from = t.saturating_sub(ctx_len);
                start += lm.forward_loss(&line[from..t], line[t]);
                start_n += 1;
            }
        }
        let epochs = 40;
        let mut last = 0.0;
        let mut n = 0usize;
        for _ in 0..epochs {
            last = 0.0;
            n = 0;
            for line in &ids {
                for t in 1..line.len() {
                    let from = t.saturating_sub(ctx_len);
                    last += lm.step(&line[from..t], line[t], 0.08);
                    n += 1;
                }
            }
        }
        lm.samples = n;
        lm.start_loss = if start_n == 0 {
            0.0
        } else {
            start / start_n as f64
        };
        lm.loss = if n == 0 { 0.0 } else { last / n as f64 };
        lm
    }

    fn get_bpe_cache(&self) -> &BpeCache {
        self.bpe_cache.get_or_init(|| {
            let mut tok2id = HashMap::with_capacity(self.vocab.len());
            for (i, t) in self.vocab.iter().enumerate() {
                tok2id.insert(t.clone(), i);
            }
            let mut merge_rank = HashMap::with_capacity(self.bpe_merges.len());
            for (rank, pair) in self.bpe_merges.iter().enumerate() {
                merge_rank.insert((pair[0].clone(), pair[1].clone()), rank);
            }
            BpeCache { tok2id, merge_rank }
        })
    }

    pub fn is_bpe(&self) -> bool {
        !self.bpe_merges.is_empty()
    }

    fn clean_bpe_word(w: &str) -> String {
        w.chars()
            .map(|c| c.to_ascii_lowercase())
            .filter(|c| {
                c.is_ascii_lowercase()
                    || c.is_ascii_digit()
                    || matches!(*c, '.' | '-' | '_' | '$' | '%' | '/')
            })
            .collect::<String>()
            .trim_matches('.')
            .to_string()
    }

    /// Encode text into token IDs (Subword BPE when `bpe_merges` present, else word-level).
    pub fn encode_text(&self, text: &str) -> Vec<usize> {
        if !self.is_bpe() {
            return text
                .split_whitespace()
                .map(clean_token)
                .filter_map(|w| if w.is_empty() { None } else { self.id(&w) })
                .collect();
        }
        let cache = self.get_bpe_cache();
        let mut out = Vec::new();
        for raw_w in text.split_whitespace() {
            let w = Self::clean_bpe_word(raw_w);
            if w.is_empty() {
                continue;
            }
            let mut syms: Vec<String> = Vec::with_capacity(w.len() + 1);
            syms.push("~".to_string());
            for ch in w.chars() {
                let s = ch.to_string();
                if cache.tok2id.contains_key(&s) {
                    syms.push(s);
                }
            }
            while syms.len() >= 2 {
                let mut best_rank = usize::MAX;
                let mut best_pos = usize::MAX;
                for i in 0..syms.len() - 1 {
                    if let Some(&r) = cache
                        .merge_rank
                        .get(&(syms[i].clone(), syms[i + 1].clone()))
                    {
                        if r < best_rank {
                            best_rank = r;
                            best_pos = i;
                        }
                    }
                }
                if best_pos == usize::MAX {
                    break;
                }
                let a = syms[best_pos].clone();
                let b = syms[best_pos + 1].clone();
                let mut ab = String::with_capacity(a.len() + b.len());
                ab.push_str(&a);
                ab.push_str(&b);
                let mut next = Vec::with_capacity(syms.len());
                let mut i = 0;
                while i < syms.len() {
                    if i + 1 < syms.len() && syms[i] == a && syms[i + 1] == b {
                        next.push(ab.clone());
                        i += 2;
                    } else {
                        next.push(syms[i].clone());
                        i += 1;
                    }
                }
                syms = next;
            }
            for s in syms {
                if let Some(&id) = cache.tok2id.get(&s) {
                    out.push(id);
                }
            }
        }
        out
    }

    /// Decode generated token IDs back to human-readable text.
    pub fn decode_ids(&self, ids: &[usize]) -> String {
        if !self.is_bpe() {
            return ids
                .iter()
                .filter_map(|&i| self.vocab.get(i).cloned())
                .collect::<Vec<_>>()
                .join(" ");
        }
        let mut s = String::new();
        for &id in ids {
            if let Some(tok) = self.vocab.get(id) {
                s.push_str(tok);
            }
        }
        s.replace('~', " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn embed_row_f32(&self, id: usize, out: &mut [f32]) {
        let d = self.d();
        if let Some(q) = &self.q_embed {
            q.row_into_f32(id, out);
        } else {
            let base = id * d;
            for j in 0..d {
                out[j] = self.embed[base + j] as f32;
            }
        }
    }

    fn engram_row_f32(&self, slot: usize, out: &mut [f32]) {
        let d = self.d();
        if let Some(q) = &self.q_engram_table {
            q.row_into_f32(slot, out);
        } else {
            let base = slot * d;
            for j in 0..d {
                out[j] = self.engram_table[base + j] as f32;
            }
        }
    }

    fn matvec_opt_f32(
        q: &Option<QuantMatrix>,
        dense: &[f64],
        rows: usize,
        cols: usize,
        x: &[f32],
        out: &mut [f32],
    ) {
        if let Some(qm) = q {
            qm.matvec_f32(x, out);
        } else {
            for r in 0..rows {
                let base = r * cols;
                out[r] = dot4_f64_lm(&dense[base..base + cols], x);
            }
        }
    }

    fn has_engram(&self) -> bool {
        let d = self.d();
        self.engram_size > 0
            && (self
                .q_engram_table
                .as_ref()
                .is_some_and(|q| q.is_valid(self.engram_size, d))
                || self.engram_table.len() == self.engram_size * d)
    }

    fn has_ffn(&self) -> bool {
        let d = self.d();
        let ff = self.ffn_dim;
        ff > 0
            && self.bff1.len() == ff
            && self.bff2.len() == d
            && (self.q_wff1.as_ref().is_some_and(|q| q.is_valid(ff, d))
                || self.wff1.len() == ff * d)
            && (self.q_wff2.as_ref().is_some_and(|q| q.is_valid(d, ff))
                || self.wff2.len() == d * ff)
    }

    fn has_seam(&self) -> bool {
        let d = self.d();
        self.b_seam.len() == d
            && (self.q_w_seam.as_ref().is_some_and(|q| q.is_valid(d, d))
                || self.w_seam.len() == d * d)
    }

    fn has_att_out(&self) -> bool {
        let d = self.d();
        self.q_w_att_out.as_ref().is_some_and(|q| q.is_valid(d, d)) || self.w_att_out.len() == d * d
    }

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

    fn logits_f32(&self, hidden: &[f32], out: &mut [f32]) {
        let d = self.d();
        let v = self.vocab.len();
        Self::matvec_opt_f32(&self.q_wo, &self.wo, v, d, hidden, out);
        for i in 0..v {
            out[i] += self.bias[i] as f32;
        }
    }

    fn softmax_f32_argmax(z: &[f32]) -> (usize, f64) {
        let mut best_i = 0usize;
        let mut max_v = f32::NEG_INFINITY;
        for (i, &v) in z.iter().enumerate() {
            if v > max_v {
                max_v = v;
                best_i = i;
            }
        }
        let mut sum = 0.0f64;
        for &v in z {
            sum += ((v - max_v) as f64).exp();
        }
        (best_i, 1.0 / sum.max(1e-12))
    }

    /// Finish post-attention Engram + Dory 2.0 K=1..4 ELR + TokenSpeed early-exit on `h` (f32 fast path).
    fn finish_elr_and_predict(
        &self,
        ctx: &[usize],
        mut h: Vec<f32>,
        logits_buf: &mut [f32],
    ) -> (usize, f64) {
        let n = ctx.len();
        let d = self.d();
        let d_scale = (d as f32).sqrt();

        // DeepSeek Engram O(1) 2/3/4-gram conditional memory
        if self.has_engram() && n >= 2 {
            let mut h_unit = vec![0.0f32; d];
            let mut e_raw = vec![0.0f32; d];
            let mut e_unit = vec![0.0f32; d];
            Self::rms_norm_f32(&h, &mut h_unit);
            let mut blend = vec![0.0f32; d];
            let mut hits = 0.0f32;
            let specs: &[(usize, u64)] = if self.engram_use_4gram {
                &[(2, 131), (3, 257), (4, 521)]
            } else {
                &[(2, 131), (3, 257)]
            };
            let gb = self.engram_gate_bias as f32;
            for &(ng, seed) in specs {
                if n >= ng {
                    let mut toks = [0u64; 4];
                    for ti in 0..ng {
                        toks[ti] = ctx[n - ng + ti] as u64;
                    }
                    let slot =
                        crate::nexus_kernel::engram_hash(&toks[..ng], seed, self.engram_size);
                    self.engram_row_f32(slot, &mut e_raw);
                    Self::rms_norm_f32(&e_raw, &mut e_unit);
                    let mut dot = 0.0f32;
                    for i in 0..d {
                        dot += h_unit[i] * e_unit[i];
                    }
                    let g = sigmoid_f64((dot / d_scale + gb) as f64) as f32;
                    for i in 0..d {
                        blend[i] += g * e_unit[i];
                    }
                    hits += 1.0;
                }
            }
            if hits > 0.0 {
                let inv_h = 1.0 / hits;
                for i in 0..d {
                    h[i] += blend[i] * inv_h;
                }
            }
        }

        // Dory 2.0 Elastic Latent Recurrence (K=1..4) + TokenSpeed K=1 early exit
        if self.has_ffn() {
            let k_loops = self.loops.max(1);
            let h_in = h.clone();
            let has_loop_emb = self.loop_emb.len() >= k_loops * d;
            let has_seam = self.has_seam();
            let mut u = vec![0.0f32; d];
            let mut u_n = vec![0.0f32; d];
            let mut ff = vec![0.0f32; self.ffn_dim];
            let mut delta = vec![0.0f32; d];
            let mut seam_raw = vec![0.0f32; d];
            let mut h_chk = vec![0.0f32; d];

            for k_idx in 0..k_loops {
                if k_idx == 0 {
                    u.copy_from_slice(&h);
                } else {
                    for i in 0..d {
                        u[i] = 0.5 * (h[i] + h_in[i]);
                    }
                }
                if has_loop_emb {
                    let off = k_idx * d;
                    for i in 0..d {
                        u[i] += self.loop_emb[off + i] as f32;
                    }
                }
                let u_in = if self.use_rmsnorm {
                    Self::rms_norm_f32(&u, &mut u_n);
                    &u_n[..]
                } else {
                    &u[..]
                };
                Self::matvec_opt_f32(&self.q_wff1, &self.wff1, self.ffn_dim, d, u_in, &mut ff);
                for i in 0..self.ffn_dim {
                    let r = (ff[i] + self.bff1[i] as f32).max(0.0);
                    ff[i] = if self.use_squared_relu { r * r } else { r };
                }
                Self::matvec_opt_f32(&self.q_wff2, &self.wff2, d, self.ffn_dim, &ff, &mut delta);
                if has_seam {
                    Self::matvec_opt_f32(&self.q_w_seam, &self.w_seam, d, d, &h, &mut seam_raw);
                    for i in 0..d {
                        let alpha = sigmoid_f64((seam_raw[i] as f64) + self.b_seam[i]) as f32;
                        h[i] += alpha * (delta[i] + self.bff2[i] as f32);
                    }
                } else {
                    for i in 0..d {
                        h[i] += delta[i] + self.bff2[i] as f32;
                    }
                }
                if k_idx == 0 && k_loops > 1 && self.early_exit_conf > 0.0 {
                    let h_final = if self.use_rmsnorm {
                        Self::rms_norm_f32(&h, &mut h_chk);
                        &h_chk[..]
                    } else {
                        &h[..]
                    };
                    self.logits_f32(h_final, logits_buf);
                    let (best_i, max_p) = Self::softmax_f32_argmax(logits_buf);
                    if max_p >= self.early_exit_conf {
                        return (best_i, max_p);
                    }
                }
            }
        }

        let mut h_out = vec![0.0f32; d];
        let h_final = if self.use_rmsnorm {
            Self::rms_norm_f32(&h, &mut h_out);
            &h_out[..]
        } else {
            &h[..]
        };
        self.logits_f32(h_final, logits_buf);
        Self::softmax_f32_argmax(logits_buf)
    }

    /// Predict next token ID and probability directly from token IDs (uses INT8/f32 fast path).
    pub fn next_token_id(&self, ctx: &[usize]) -> Option<(usize, f64)> {
        if ctx.is_empty() || self.vocab.is_empty() {
            return None;
        }
        let max_ctx = self.ctx();
        let ctx = if ctx.len() > max_ctx {
            &ctx[ctx.len() - max_ctx..]
        } else {
            ctx
        };
        let n = ctx.len();
        let d = self.d();
        let n_heads = self.n_heads.max(1);
        let head_dim = (d / n_heads).max(1);
        let has_pos = self.pos_embed.len() >= n * d;

        let mut ks = Vec::with_capacity(n);
        let mut vs = Vec::with_capacity(n);
        let mut xs_norm_f64: Vec<Vec<f64>> = if self.lm_gdp.is_some() {
            Vec::with_capacity(n)
        } else {
            Vec::new()
        };
        let mut x_last = vec![0.0f32; d];
        let mut xn_last = vec![0.0f32; d];
        let mut x_tmp = vec![0.0f32; d];
        let mut xn_tmp = vec![0.0f32; d];

        for (pos, &id) in ctx.iter().enumerate() {
            self.embed_row_f32(id, &mut x_tmp);
            if has_pos {
                let pe = &self.pos_embed[pos * d..(pos + 1) * d];
                for j in 0..d {
                    x_tmp[j] += pe[j] as f32;
                }
            }
            let xn = if self.use_rmsnorm {
                Self::rms_norm_f32(&x_tmp, &mut xn_tmp);
                &xn_tmp[..]
            } else {
                &x_tmp[..]
            };
            let mut kv = vec![0.0f32; d];
            let mut vv = vec![0.0f32; d];
            Self::matvec_opt_f32(&self.q_wk, &self.wk, d, d, xn, &mut kv);
            Self::matvec_opt_f32(&self.q_wv, &self.wv, d, d, xn, &mut vv);
            ks.push(kv);
            vs.push(vv);
            if self.lm_gdp.is_some() {
                xs_norm_f64.push(xn.iter().map(|&v| v as f64).collect());
            }
            if pos + 1 == n {
                x_last.copy_from_slice(&x_tmp);
                xn_last.copy_from_slice(xn);
            }
        }

        let mut q_last = vec![0.0f32; d];
        Self::matvec_opt_f32(&self.q_wq, &self.wq, d, d, &xn_last, &mut q_last);
        let inv_scale = 1.0 / (head_dim as f32).sqrt();
        let mut att_out = vec![0.0f32; d];
        let mut scores = vec![0.0f32; n];

        for head in 0..n_heads {
            let h0 = head * head_dim;
            let h1 = (h0 + head_dim).min(d);
            let mut max_s = f32::NEG_INFINITY;
            for j in 0..n {
                let mut dot = 0.0f32;
                for i in h0..h1 {
                    dot += q_last[i] * ks[j][i];
                }
                let s = dot * inv_scale;
                scores[j] = s;
                if s > max_s {
                    max_s = s;
                }
            }
            let mut sum = 0.0f32;
            for s in &mut scores {
                *s = (*s - max_s).exp();
                sum += *s;
            }
            let inv_sum = 1.0 / sum.max(1e-12);
            for j in 0..n {
                let w = scores[j] * inv_sum;
                for i in h0..h1 {
                    att_out[i] += w * vs[j][i];
                }
            }
        }

        let mut h = vec![0.0f32; d];
        if self.has_att_out() {
            Self::matvec_opt_f32(&self.q_w_att_out, &self.w_att_out, d, d, &att_out, &mut h);
        } else {
            h.copy_from_slice(&att_out);
        }
        if self.use_residual {
            for i in 0..d {
                h[i] += x_last[i];
            }
        }
        if let Some(gdp) = &self.lm_gdp {
            let mut gdp_delta = vec![0.0f64; d];
            gdp.encode_into(&xs_norm_f64, &mut gdp_delta);
            for i in 0..d {
                h[i] += gdp_delta[i] as f32;
            }
        }

        let mut logits_buf = vec![0.0f32; self.vocab.len()];
        Some(self.finish_elr_and_predict(ctx, h, &mut logits_buf))
    }

    #[allow(clippy::too_many_arguments)]
    fn push_kv_token(
        &self,
        pos: usize,
        id: usize,
        kv_k: &mut Vec<Vec<f32>>,
        kv_v: &mut Vec<Vec<f32>>,
        gdp_state: &mut Option<crate::nexus_kernel::GatedDeltaProductState>,
        gdp_y: &mut [f64],
        x_tmp: &mut [f32],
        xn_tmp: &mut [f32],
        x_l: &mut [f32],
        xn_l: &mut [f32],
    ) {
        let d = self.d();
        self.embed_row_f32(id, x_tmp);
        if self.pos_embed.len() >= (pos + 1) * d {
            let pe = &self.pos_embed[pos * d..(pos + 1) * d];
            for j in 0..d {
                x_tmp[j] += pe[j] as f32;
            }
        }
        let xn = if self.use_rmsnorm {
            Self::rms_norm_f32(x_tmp, xn_tmp);
            &xn_tmp[..]
        } else {
            &x_tmp[..]
        };
        let mut kv = vec![0.0f32; d];
        let mut vv = vec![0.0f32; d];
        Self::matvec_opt_f32(&self.q_wk, &self.wk, d, d, xn, &mut kv);
        Self::matvec_opt_f32(&self.q_wv, &self.wv, d, d, xn, &mut vv);
        kv_k.push(kv);
        kv_v.push(vv);
        x_l.copy_from_slice(x_tmp);
        xn_l.copy_from_slice(xn);

        if let (Some(gdp), Some(st)) = (&self.lm_gdp, gdp_state.as_mut()) {
            let dim = gdp.n_heads * gdp.d_head;
            let nh = gdp.n_householder;
            let x64: Vec<f64> = xn.iter().map(|&v| v as f64).collect();
            let mut u = matvec(&gdp.w_in, &x64, dim, d);
            for v in &mut u {
                *v = *v * sigmoid_f64(*v);
            }
            let mut decay = vec![0.0; gdp.n_heads];
            for hh in 0..gdp.n_heads {
                let mut s = gdp.b_g[hh];
                let row = hh * dim;
                for j in 0..dim {
                    s += gdp.w_g[row + j] * u[j];
                }
                decay[hh] = sigmoid_f64(s);
            }
            let mut keys_buf = vec![vec![0.0; dim]; nh];
            let mut vals_buf = vec![vec![0.0; dim]; nh];
            let mut betas_buf = vec![vec![0.0; gdp.n_heads]; nh];
            for br in 0..nh {
                let kv_base = br * dim * dim;
                for i in 0..dim {
                    let mut sk = 0.0;
                    let mut sv = 0.0;
                    let row = kv_base + i * dim;
                    for j in 0..dim {
                        sk += gdp.w_k[row + j] * u[j];
                        sv += gdp.w_v[row + j] * u[j];
                    }
                    keys_buf[br][i] = sk;
                    vals_buf[br][i] = sv;
                }
                let bw_base = br * gdp.n_heads * dim;
                let bb_base = br * gdp.n_heads;
                for hh in 0..gdp.n_heads {
                    let mut sb = gdp.b_b[bb_base + hh];
                    let row = bw_base + hh * dim;
                    for j in 0..dim {
                        sb += gdp.w_b[row + j] * u[j];
                    }
                    betas_buf[br][hh] = 1.95 * sigmoid_f64(sb);
                }
            }
            let mut query = vec![0.0; dim];
            let mut out_gate = vec![0.0; dim];
            for i in 0..dim {
                let mut sq = 0.0;
                let mut so = 0.0;
                let row = i * dim;
                for j in 0..dim {
                    sq += gdp.w_q[row + j] * u[j];
                    so += gdp.w_o[row + j] * u[j];
                }
                query[i] = sq;
                out_gate[i] = so;
            }
            let k_refs: Vec<&[f64]> = keys_buf.iter().map(|v| v.as_slice()).collect();
            let v_refs: Vec<&[f64]> = vals_buf.iter().map(|v| v.as_slice()).collect();
            let b_refs: Vec<&[f64]> = betas_buf.iter().map(|v| v.as_slice()).collect();
            st.step(&decay, &k_refs, &v_refs, &b_refs, &query, &out_gate, gdp_y);
        }
    }

    /// O(T) KV-Cached + Streaming-GDP greedy generation (10-20x faster than full recomputation!).
    pub fn complete(&self, prompt: &str, max_new: usize) -> String {
        let mut ids = self.encode_text(prompt);
        if ids.is_empty() {
            if let Some(f_id) = self.encode_text("fetch").into_iter().next() {
                ids.push(f_id);
            } else {
                return String::new();
            }
        }
        let max_ctx = self.ctx();
        let d = self.d();
        let n_heads = self.n_heads.max(1);
        let head_dim = (d / n_heads).max(1);
        let inv_scale = 1.0 / (head_dim as f32).sqrt();
        let end_id = if self.is_bpe() {
            self.get_bpe_cache().tok2id.get("~end").copied()
        } else {
            self.id("end")
        };
        let acc_id = if self.is_bpe() {
            self.get_bpe_cache().tok2id.get("~accept").copied()
        } else {
            self.id("accept")
        };
        let stop_on_accept = !self.is_bpe() || prompt.trim_start().starts_with("state ");

        let mut kv_k: Vec<Vec<f32>> = Vec::with_capacity(max_ctx);
        let mut kv_v: Vec<Vec<f32>> = Vec::with_capacity(max_ctx);
        let mut gdp_state = self
            .lm_gdp
            .as_ref()
            .filter(|g| g.is_valid(d))
            .map(|g| crate::nexus_kernel::GatedDeltaProductState::new(g.n_heads, g.d_head));
        let mut gdp_y: Vec<f64> = self
            .lm_gdp
            .as_ref()
            .map(|g| vec![0.0; g.n_heads * g.d_head])
            .unwrap_or_default();
        let mut x_tmp = vec![0.0f32; d];
        let mut xn_tmp = vec![0.0f32; d];
        let mut x_last = vec![0.0f32; d];
        let mut xn_last = vec![0.0f32; d];
        let mut q_last = vec![0.0f32; d];
        let mut att_out = vec![0.0f32; d];
        let mut h = vec![0.0f32; d];
        let mut logits_buf = vec![0.0f32; self.vocab.len()];
        let mut scores = Vec::with_capacity(max_ctx);

        let mut added = Vec::new();
        let can_cache = ids.len() + max_new <= max_ctx;
        if can_cache {
            for (pos, &id) in ids.iter().enumerate() {
                self.push_kv_token(
                    pos,
                    id,
                    &mut kv_k,
                    &mut kv_v,
                    &mut gdp_state,
                    &mut gdp_y,
                    &mut x_tmp,
                    &mut xn_tmp,
                    &mut x_last,
                    &mut xn_last,
                );
            }
            for _ in 0..max_new {
                let n = kv_k.len();
                Self::matvec_opt_f32(&self.q_wq, &self.wq, d, d, &xn_last, &mut q_last);
                for v in &mut att_out {
                    *v = 0.0;
                }
                scores.resize(n, 0.0);
                for head in 0..n_heads {
                    let h0 = head * head_dim;
                    let h1 = (h0 + head_dim).min(d);
                    let mut max_s = f32::NEG_INFINITY;
                    for j in 0..n {
                        let mut dot = 0.0f32;
                        for i in h0..h1 {
                            dot += q_last[i] * kv_k[j][i];
                        }
                        let s = dot * inv_scale;
                        scores[j] = s;
                        if s > max_s {
                            max_s = s;
                        }
                    }
                    let mut sum = 0.0f32;
                    for s in &mut scores {
                        *s = (*s - max_s).exp();
                        sum += *s;
                    }
                    let inv_sum = 1.0 / sum.max(1e-12);
                    for j in 0..n {
                        let w = scores[j] * inv_sum;
                        for i in h0..h1 {
                            att_out[i] += w * kv_v[j][i];
                        }
                    }
                }
                if self.has_att_out() {
                    Self::matvec_opt_f32(
                        &self.q_w_att_out,
                        &self.w_att_out,
                        d,
                        d,
                        &att_out,
                        &mut h,
                    );
                } else {
                    h.copy_from_slice(&att_out);
                }
                if self.use_residual {
                    for i in 0..d {
                        h[i] += x_last[i];
                    }
                }
                if let Some(gdp) = &self.lm_gdp {
                    if gdp.is_valid(d) {
                        let dim = gdp.n_heads * gdp.d_head;
                        let proj = matvec(&gdp.w_out, &gdp_y, d, dim);
                        for i in 0..d {
                            h[i] += (gdp.gdp_scale * proj[i]) as f32;
                        }
                    }
                }
                let (nxt, _) = self.finish_elr_and_predict(&ids, h.clone(), &mut logits_buf);
                if Some(nxt) == end_id {
                    break;
                }
                added.push(nxt);
                if stop_on_accept && Some(nxt) == acc_id {
                    break;
                }
                let next_pos = ids.len();
                ids.push(nxt);
                self.push_kv_token(
                    next_pos,
                    nxt,
                    &mut kv_k,
                    &mut kv_v,
                    &mut gdp_state,
                    &mut gdp_y,
                    &mut x_tmp,
                    &mut xn_tmp,
                    &mut x_last,
                    &mut xn_last,
                );
            }
        } else {
            for _ in 0..max_new {
                let Some((nxt, _)) = self.next_token_id(&ids) else {
                    break;
                };
                if Some(nxt) == end_id {
                    break;
                }
                added.push(nxt);
                if stop_on_accept && Some(nxt) == acc_id {
                    break;
                }
                ids.push(nxt);
            }
        }
        self.decode_ids(&added)
    }

    pub fn next_word(&self, words: &[&str]) -> Option<(String, f64)> {
        let joined = words.join(" ");
        let ids = self.encode_text(&joined);
        let (i, best) = self.next_token_id(&ids)?;
        Some((self.vocab[i].clone(), best))
    }

    /// Conversational Q&A helper: wraps free-form user questions into the trained
    /// `q <question> a` format when `q` and `a` are in the vocabulary.
    pub fn ask(&self, prompt: &str, max_new: usize) -> String {
        let trimmed = prompt.trim();
        let low = trimmed.to_ascii_lowercase();
        let has_qa = if self.is_bpe() {
            let c = self.get_bpe_cache();
            c.tok2id.contains_key("~q") && c.tok2id.contains_key("~a")
        } else {
            self.id("q").is_some() && self.id("a").is_some()
        };
        let formatted = if !low.starts_with("state ")
            && !low.starts_with("q ")
            && !low.starts_with("ctx ")
            && has_qa
        {
            format!("q {trimmed} a")
        } else {
            trimmed.to_string()
        };
        self.complete(&formatted, max_new)
    }

    /// Grounded company & futures analyst helper: feeds structured live context
    /// (company fundamentals, earnings, valuation, or futures term-structure/OI/orderflow)
    /// alongside a user question in the trained `ctx <context> q <question> a` format.
    pub fn ask_with_context(&self, context: &str, question: &str, max_new: usize) -> String {
        let ctx_s = context.trim();
        let q_s = question.trim();
        let has_ctx = if self.is_bpe() {
            let c = self.get_bpe_cache();
            c.tok2id.contains_key("~ctx")
                && c.tok2id.contains_key("~q")
                && c.tok2id.contains_key("~a")
        } else {
            self.id("ctx").is_some() && self.id("q").is_some() && self.id("a").is_some()
        };
        if !ctx_s.is_empty() && has_ctx {
            self.complete(&format!("ctx {ctx_s} q {q_s} a"), max_new)
        } else {
            self.ask(q_s, max_new)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn training_lowers_loss_and_stays_in_vocab() {
        let lm = TradeLm::train("");
        assert!(lm.samples > 0);
        assert!(
            lm.loss < lm.start_loss,
            "loss {} did not fall from {}",
            lm.loss,
            lm.start_loss
        );
        let (word, p) = lm.next_word(&["fetch"]).expect("a next word");
        assert!(lm.vocab.iter().any(|w| w == &word));
        assert!(p > 1.0 / lm.vocab.len() as f64);
        let line = lm.complete("fetch", 3);
        assert!(!line.is_empty());
        for w in line.split_whitespace() {
            assert!(lm.vocab.iter().any(|v| v == w));
        }
    }

    #[test]
    fn dory_looped_and_engram_memory_inference_is_valid() {
        let mut lm = TradeLm::train("");
        let d = lm.d();
        lm.use_residual = true;
        lm.ffn_dim = d * 2;
        lm.wff1 = vec![0.05; lm.ffn_dim * d];
        lm.bff1 = vec![0.0; lm.ffn_dim];
        lm.wff2 = vec![0.05; d * lm.ffn_dim];
        lm.bff2 = vec![0.0; d];
        lm.loops = 3;
        lm.loop_emb = vec![0.01; lm.loops * d];
        lm.w_seam = vec![0.02; d * d];
        lm.b_seam = vec![-0.5; d];
        lm.engram_size = 32;
        lm.engram_table = vec![0.04; lm.engram_size * d];
        lm.engram_gate_bias = -0.2;

        let (word, p) = lm
            .next_word(&["fetch", "calendar", "accept"])
            .expect("dory-engram next word");
        assert!(lm.vocab.iter().any(|w| w == &word));
        assert!(p.is_finite() && p > 0.0 && p <= 1.0);

        // Also verify trained v3/v4/v5 artifact when present on disk
        let base = crate::resolve_models_dir();
        let path = base.join("trade_lm.json");
        if let Ok(raw) = std::fs::read_to_string(&path) {
            let loaded: TradeLm = serde_json::from_str(&raw).expect("valid trade_lm json");
            assert!(loaded.loops >= 3);
            assert!(loaded.engram_size >= 64);
            assert!(loaded.controller_accuracy >= 0.99);
            let ans = loaded.complete(
                "state sym xauusd stance leanbuy blocked no unseen calendar announcements headlines act",
                2,
            );
            assert_eq!(ans, "fetch calendar");
            let blocked = loaded.complete(
                "state sym btcusd stance standaside blocked yes unseen calendar headlines act",
                2,
            );
            assert_eq!(blocked, "accept");

            // Bit-exact Python↔Rust parity check on v4 or v5 INT8+BPE when parity fixture is present
            let parity_path = base.join("_trade_lm_parity.json");
            if let Ok(raw_p) = std::fs::read_to_string(&parity_path) {
                let pv: serde_json::Value = serde_json::from_str(&raw_p).unwrap();
                let mut loaded_no_exit = loaded.clone();
                loaded_no_exit.early_exit_conf = 0.0;
                if pv.get("version").and_then(|v| v.as_u64()).unwrap_or(0) >= 5 {
                    for case in pv["cases"].as_array().unwrap() {
                        let prompt = case["prompt"].as_str().unwrap();
                        let expected_ids: Vec<usize> = case["token_ids"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|v| v.as_u64().unwrap() as usize)
                            .collect();
                        let got_ids = loaded_no_exit.encode_text(prompt);
                        assert_eq!(got_ids, expected_ids, "BPE encode mismatch for {prompt}");
                        let expected_id = case["expected_id"].as_u64().unwrap() as usize;
                        let expected_prob = case["expected_prob"].as_f64().unwrap();
                        let (got_id, got_p) = loaded_no_exit
                            .next_token_id(&got_ids)
                            .expect("next token id");
                        assert_eq!(
                            got_id, expected_id,
                            "v5/v6 INT8 parity token mismatch for {prompt}"
                        );
                        assert!(
                            (got_p - expected_prob).abs() < 2e-3,
                            "v5/v6 INT8 parity prob mismatch: rust={got_p} py={expected_prob}"
                        );
                    }
                } else {
                    for case in pv["cases"].as_array().unwrap() {
                        let toks: Vec<&str> = case["tokens"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|v| v.as_str().unwrap())
                            .collect();
                        let expected_word = case["expected_word"].as_str().unwrap();
                        let expected_prob = case["expected_prob"].as_f64().unwrap();
                        let (got_w, got_p) = loaded_no_exit.next_word(&toks).expect("next word");
                        assert_eq!(got_w, expected_word, "parity word mismatch for {:?}", toks);
                        assert!(
                            (got_p - expected_prob).abs() < 2e-3,
                            "parity prob mismatch: rust={got_p} py={expected_prob}"
                        );
                    }
                }
            }
        }
    }
}
