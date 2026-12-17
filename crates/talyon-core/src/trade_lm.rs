//! A small trading language model, trained locally and run on-device in pure Rust.
//!
//! Causal scaled dot-product self-attention + optional positional embeddings, residual
//! connection, and Feed-Forward Network block (`tools/train_trade_lm.py` ->
//! `data/models/trade_lm.json`). Handles both review-controller action routing
//! (`fetch calendar | fetch announcements | fetch headlines | accept`) and grounded
//! conversational Q&A about our trading desk, strategies, risk rules, and macro drivers.

use serde::{Deserialize, Serialize};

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradeLm {
    pub vocab: Vec<String>,
    #[serde(default = "default_d")]
    pub d_model: usize,
    #[serde(default)]
    pub ffn_dim: usize,
    #[serde(default = "default_ctx")]
    pub ctx_len: usize,
    #[serde(default)]
    pub use_residual: bool,
    pub embed: Vec<f64>,
    #[serde(default)]
    pub pos_embed: Vec<f64>,
    pub wq: Vec<f64>,
    pub wk: Vec<f64>,
    pub wv: Vec<f64>,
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

impl TradeLm {
    fn new(vocab: Vec<String>) -> Self {
        let v = vocab.len();
        let d = DEFAULT_D;
        let mut rng = Rng(0x5EED_7A11);
        let scale = 0.05;
        let fill = |n: usize, rng: &mut Rng| (0..n).map(|_| rng.next() * scale).collect();
        Self {
            d_model: d,
            ffn_dim: 0,
            ctx_len: DEFAULT_CTX,
            use_residual: false,
            embed: fill(v * d, &mut rng),
            pos_embed: Vec::new(),
            wq: fill(d * d, &mut rng),
            wk: fill(d * d, &mut rng),
            wv: fill(d * d, &mut rng),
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
        }
    }

    pub fn load_installed() -> Option<Self> {
        let mut paths = Vec::with_capacity(2);
        if let Ok(dir) =
            std::env::var("TALYON_MODELS_DIR").or_else(|_| std::env::var("GD_MODELS_DIR"))
        {
            let trimmed = dir.trim();
            if !trimmed.is_empty() {
                paths.push(std::path::PathBuf::from(trimmed).join("trade_lm.json"));
            }
        }
        paths.push(std::path::PathBuf::from("data/models/trade_lm.json"));
        for path in paths {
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
        let has_pos = self.pos_embed.len() >= n * d;
        let mut xs: Vec<Vec<f64>> = Vec::with_capacity(n);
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
            k.push(matvec(&self.wk, &x, d, d));
            v.push(matvec(&self.wv, &x, d, d));
            xs.push(x);
        }
        let last = n - 1;
        let q_last = matvec(&self.wq, &xs[last], d, d);
        let scale = (d as f64).sqrt();
        let mut scores = vec![0.0; n];
        for j in 0..n {
            scores[j] = q_last.iter().zip(&k[j]).map(|(a, b)| a * b).sum::<f64>() / scale;
        }
        let a = softmax(&scores);
        let mut h = vec![0.0; d];
        for j in 0..n {
            for i in 0..d {
                h[i] += a[j] * v[j][i];
            }
        }
        if self.use_residual {
            for i in 0..d {
                h[i] += xs[last][i];
            }
        }
        if self.ffn_dim > 0
            && self.wff1.len() == self.ffn_dim * d
            && self.bff1.len() == self.ffn_dim
            && self.wff2.len() == d * self.ffn_dim
            && self.bff2.len() == d
        {
            let mut ff = matvec(&self.wff1, &h, self.ffn_dim, d);
            for i in 0..self.ffn_dim {
                ff[i] = (ff[i] + self.bff1[i]).max(0.0);
            }
            let delta = matvec(&self.wff2, &ff, d, self.ffn_dim);
            for i in 0..d {
                h[i] += delta[i] + self.bff2[i];
            }
        }
        h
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

    pub fn next_word(&self, words: &[&str]) -> Option<(String, f64)> {
        let ctx: Vec<usize> = words
            .iter()
            .filter_map(|w| self.id(&clean_token(w)))
            .collect();
        if ctx.is_empty() || self.vocab.is_empty() {
            return None;
        }
        let max_ctx = self.ctx();
        let ctx = if ctx.len() > max_ctx {
            ctx[ctx.len() - max_ctx..].to_vec()
        } else {
            ctx
        };
        let hidden = self.forward_hidden(&ctx);
        let p = softmax(&self.logits(&hidden));
        let (i, best) = p.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
        Some((self.vocab[i].clone(), *best))
    }

    /// Greedy continuation, at most `max_new` words, stopping on `end` or `accept`.
    pub fn complete(&self, prompt: &str, max_new: usize) -> String {
        let mut words: Vec<String> = prompt
            .split_whitespace()
            .map(clean_token)
            .filter(|w| !w.is_empty() && self.id(w).is_some())
            .collect();
        if words.is_empty() {
            words.push("fetch".into());
        }
        let mut added = Vec::new();
        for _ in 0..max_new {
            let refs: Vec<&str> = words.iter().map(String::as_str).collect();
            let Some((next, _)) = self.next_word(&refs) else {
                break;
            };
            if next == "end" {
                break;
            }
            added.push(next.clone());
            if next == "accept" {
                break;
            }
            words.push(next);
        }
        added.join(" ")
    }

    /// Conversational Q&A helper: wraps free-form user questions into the trained
    /// `q <question> a` format when `q` and `a` are in the vocabulary.
    pub fn ask(&self, prompt: &str, max_new: usize) -> String {
        let trimmed = prompt.trim();
        let low = trimmed.to_ascii_lowercase();
        let formatted = if !low.starts_with("state ")
            && !low.starts_with("q ")
            && self.id("q").is_some()
            && self.id("a").is_some()
        {
            format!("q {trimmed} a")
        } else {
            trimmed.to_string()
        };
        self.complete(&formatted, max_new)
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
}
