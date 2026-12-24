//! Trained trading decision model.
//!
//! Supports:
//! - On-device 3-class logistic model (`weights`/`bias`) trained on closed candles.
//! - 1-hidden-layer MLP (`w1`, `b1`, `w2`, `b2`) — legacy 8/16-feature JSON models.
//! - 2-hidden-layer Triple-Barrier MLP (`w1`, `b1`, `w2`, `b2`, `w3`, `b3`) on 24 causal
//!   features (`tools/train_gpu.py` v3 -> `data/models/swing.json` and `scalp.json`).
//!
//! Every feature at bar `i` uses only `bars[0..=i]` (strictly causal). Training refuses
//! to save when the chronological 30% holdout log-loss does not beat base-rate guessing.

use crate::model::Bar;
use serde::{Deserialize, Serialize};

pub const FEATURES: usize = 24;
const HORIZON: usize = 8;
const THRESHOLD_ATR: f64 = 0.25;
const CLASSES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Label {
    Buy,
    Sell,
    Flat,
}

impl Label {
    fn index(self) -> usize {
        match self {
            Label::Buy => 0,
            Label::Sell => 1,
            Label::Flat => 2,
        }
    }
    fn from_return(r: f64) -> Self {
        if r > THRESHOLD_ATR {
            Label::Buy
        } else if r < -THRESHOLD_ATR {
            Label::Sell
        } else {
            Label::Flat
        }
    }
}

#[derive(Debug, Clone)]
pub struct Sample {
    pub features: [f64; FEATURES],
    pub label: Label,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradeModel {
    pub mean: Vec<f64>,
    pub std: Vec<f64>,
    /// Row-major, 3 x feat_n. Class order: buy, sell, flat (logistic fallback).
    pub weights: Vec<f64>,
    pub bias: Vec<f64>,
    /// Hidden layer 1 of the trained network. Empty for the logistic model.
    #[serde(default)]
    pub w1: Vec<f64>,
    #[serde(default)]
    pub b1: Vec<f64>,
    /// Layer 2: output layer for 1-hidden-layer MLP, or hidden layer 2 when `w3` is present.
    #[serde(default)]
    pub w2: Vec<f64>,
    #[serde(default)]
    pub b2: Vec<f64>,
    /// Output layer of the 2-hidden-layer v3 Triple-Barrier network (`C x H2`).
    #[serde(default)]
    pub w3: Vec<f64>,
    #[serde(default)]
    pub b3: Vec<f64>,
    #[serde(default)]
    pub profile: String,
    #[serde(default)]
    pub symbols: Vec<String>,
    #[serde(default)]
    pub device: String,
    #[serde(default)]
    pub feature_version: u32,
    #[serde(default)]
    pub holdout_pf: f64,
    #[serde(default)]
    pub holdout_calls: usize,
    #[serde(default)]
    pub holdout_net_r: f64,
    pub samples: usize,
    pub holdout: usize,
    pub holdout_logloss: f64,
    pub baseline_logloss: f64,
    /// Year-by-year unseen results, when the trainer ran a walk-forward test.
    /// The evidence gate then needs most years to be profitable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walk_forward: Option<crate::market_models::WalkForward>,
    /// Optional Nexus v4/v5 (`Dory 2.0 + DeepSeek Engram + TokenSpeed`) kernel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nexus: Option<crate::nexus_kernel::NexusKernel>,
    /// Optional calibrated decision gate thresholds learned on validation fold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_prob: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_gap: Option<f64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Probabilities {
    pub p_buy: f64,
    pub p_sell: f64,
    pub p_flat: f64,
}

fn sigmoid_stable(z: &[f64]) -> [f64; CLASSES] {
    let max = z.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mut e = [0.0; CLASSES];
    let mut sum = 0.0;
    for i in 0..CLASSES {
        e[i] = (z[i] - max).exp();
        sum += e[i];
    }
    if sum == 0.0 {
        return [1.0 / 3.0; CLASSES];
    }
    for v in &mut e {
        *v /= sum;
    }
    e
}

fn ema_last(values: &[f64], period: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; values.len()];
    if values.len() < period || period == 0 {
        return out;
    }
    let k = 2.0 / (period as f64 + 1.0);
    let mut prev = values[..period].iter().sum::<f64>() / period as f64;
    out[period - 1] = prev;
    for i in period..values.len() {
        prev = values[i] * k + prev * (1.0 - k);
        out[i] = prev;
    }
    out
}

fn atr_series(bars: &[Bar], period: usize) -> Vec<f64> {
    let n = bars.len();
    let mut out = vec![f64::NAN; n];
    if n < period || period == 0 {
        return out;
    }
    let mut tr = vec![0.0; n];
    for k in 0..n {
        let prev_c = if k == 0 {
            bars[0].close
        } else {
            bars[k - 1].close
        };
        tr[k] = (bars[k].high - bars[k].low)
            .max((bars[k].high - prev_c).abs())
            .max((bars[k].low - prev_c).abs());
    }
    let mut sum: f64 = tr[..period].iter().sum();
    out[period - 1] = sum / period as f64;
    for k in period..n {
        sum += tr[k] - tr[k - period];
        out[k] = sum / period as f64;
    }
    out
}

fn rsi_at(closes: &[f64], i: usize, period: usize) -> f64 {
    if i < period {
        return f64::NAN;
    }
    let mut gain = 0.0;
    let mut loss = 0.0;
    for k in (i + 1 - period)..=i {
        let d = closes[k] - closes[k - 1];
        if d >= 0.0 {
            gain += d;
        } else {
            loss -= d;
        }
    }
    if loss == 0.0 {
        return 100.0;
    }
    let rs = (gain / period as f64) / (loss / period as f64);
    100.0 - 100.0 / (1.0 + rs)
}

struct Precomputed {
    closes: Vec<f64>,
    ema9: Vec<f64>,
    ema21: Vec<f64>,
    ema50: Vec<f64>,
    ema200: Vec<f64>,
    atr: Vec<f64>,
    atr_mean: Vec<f64>,
    vwap: Vec<f64>,
    pdh: Vec<f64>,
    pdl: Vec<f64>,
    fvg_bias: Vec<f64>,
}

impl Precomputed {
    fn build(bars: &[Bar]) -> Self {
        let n = bars.len();
        let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
        let ema9 = ema_last(&closes, 9);
        let ema21 = ema_last(&closes, 21);
        let ema50_raw = ema_last(&closes, 50);
        let ema200_raw = ema_last(&closes, 200);
        let ema50: Vec<f64> = (0..n)
            .map(|i| {
                if ema50_raw[i].is_finite() {
                    ema50_raw[i]
                } else {
                    ema21[i]
                }
            })
            .collect();
        let ema200: Vec<f64> = (0..n)
            .map(|i| {
                if ema200_raw[i].is_finite() {
                    ema200_raw[i]
                } else {
                    ema50[i]
                }
            })
            .collect();
        let atr = atr_series(bars, 14);

        let mut atr_mean = vec![f64::NAN; n];
        let mut run = 0.0;
        let mut q = std::collections::VecDeque::with_capacity(101);
        for i in 0..n {
            if atr[i].is_finite() {
                run += atr[i];
                q.push_back(atr[i]);
                if q.len() > 100 {
                    if let Some(old) = q.pop_front() {
                        run -= old;
                    }
                }
                atr_mean[i] = run / q.len() as f64;
            }
        }

        // Intraday UTC VWAP + prior day high/low
        let mut vwap = vec![0.0; n];
        let mut pdh = vec![f64::NAN; n];
        let mut pdl = vec![f64::NAN; n];
        let mut cur_day = i64::MIN;
        let mut day_hi = f64::NEG_INFINITY;
        let mut day_lo = f64::INFINITY;
        let mut prev_hi = f64::NAN;
        let mut prev_lo = f64::NAN;
        let mut cum_pv = 0.0;
        let mut cum_v = 0.0;
        for i in 0..n {
            let d = bars[i].time.div_euclid(86_400);
            if d != cur_day {
                if cur_day != i64::MIN {
                    prev_hi = day_hi;
                    prev_lo = day_lo;
                }
                cur_day = d;
                day_hi = bars[i].high;
                day_lo = bars[i].low;
                cum_pv = 0.0;
                cum_v = 0.0;
            } else {
                if bars[i].high > day_hi {
                    day_hi = bars[i].high;
                }
                if bars[i].low < day_lo {
                    day_lo = bars[i].low;
                }
            }
            let tp = (bars[i].high + bars[i].low + bars[i].close) / 3.0;
            let vol = bars[i].volume.max(1.0);
            cum_pv += tp * vol;
            cum_v += vol;
            vwap[i] = cum_pv / cum_v;
            pdh[i] = prev_hi;
            pdl[i] = prev_lo;
        }

        // Unmitigated opposing FVG bias (matches tools/train_gpu.py)
        let mut fvg_bias = vec![0.0; n];
        let mut bull_fvgs: Vec<(f64, f64)> = Vec::new();
        let mut bear_fvgs: Vec<(f64, f64)> = Vec::new();
        for i in 2..n {
            bull_fvgs.retain(|&(lo, _)| bars[i].low > lo);
            bear_fvgs.retain(|&(_, hi)| bars[i].high < hi);
            if bars[i].low > bars[i - 2].high {
                bull_fvgs.push((bars[i - 2].high, bars[i].low));
                if bull_fvgs.len() > 16 {
                    bull_fvgs.remove(0);
                }
            }
            if bars[i].high < bars[i - 2].low {
                bear_fvgs.push((bars[i].high, bars[i - 2].low));
                if bear_fvgs.len() > 16 {
                    bear_fvgs.remove(0);
                }
            }
            let ai = atr[i];
            if ai.is_finite() && ai > 0.0 {
                let ci = bars[i].close;
                let opp_bear = bear_fvgs
                    .iter()
                    .any(|&(lo, _)| lo >= ci - 0.1 * ai && lo <= ci + 1.5 * ai);
                let opp_bull = bull_fvgs
                    .iter()
                    .any(|&(_, hi)| hi <= ci + 0.1 * ai && hi >= ci - 1.5 * ai);
                let has_bull = !bull_fvgs.is_empty();
                let has_bear = !bear_fvgs.is_empty();
                fvg_bias[i] = if !opp_bear && has_bull && !has_bear {
                    1.0
                } else if !opp_bull && has_bear && !has_bull {
                    -1.0
                } else if opp_bear && !opp_bull {
                    -0.5
                } else if opp_bull && !opp_bear {
                    0.5
                } else {
                    0.0
                };
            }
        }

        Self {
            closes,
            ema9,
            ema21,
            ema50,
            ema200,
            atr,
            atr_mean,
            vwap,
            pdh,
            pdl,
            fvg_bias,
        }
    }

    fn features_at(&self, bars: &[Bar], i: usize) -> Option<[f64; FEATURES]> {
        if i < 21 || i >= bars.len() {
            return None;
        }
        let atr = self.atr[i];
        let atr_m = self.atr_mean[i];
        if !(atr.is_finite() && atr > 0.0 && atr_m.is_finite() && atr_m > 0.0)
            || !self.ema21[i].is_finite()
        {
            return None;
        }
        let rsi = rsi_at(&self.closes, i, 14);
        if !rsi.is_finite() {
            return None;
        }
        let ret = |n: usize| ((self.closes[i] - self.closes[i - n]) / atr).clamp(-8.0, 8.0);
        let r1 = ret(1);
        let r4 = ret(4);
        let r16 = ret(16);
        let range = (bars[i].high - bars[i].low).max(1e-9);
        let body_pol = (bars[i].close - bars[i].open) / range;
        let hour = ((bars[i].time.rem_euclid(86_400)) / 3600) as f64;
        let ibs = (bars[i].close - bars[i].low) / range;

        let e9_21 = ((self.ema9[i] - self.ema21[i]) / atr).clamp(-6.0, 6.0);
        let e21_50 = ((self.ema21[i] - self.ema50[i]) / atr).clamp(-8.0, 8.0);
        let d_vwap = ((self.closes[i] - self.vwap[i]) / atr).clamp(-6.0, 6.0);

        let mut flow3 = 0.0;
        for k in (i - 2)..=i {
            let rk = (bars[k].high - bars[k].low).max(1e-9);
            flow3 += (bars[k].close - bars[k].open) / rk;
        }
        flow3 /= 3.0;

        let vol_reg = (atr / atr_m - 1.0).clamp(-3.0, 3.0);
        let pd_pos = if self.pdh[i].is_finite() && self.pdl[i].is_finite() {
            let span = (self.pdh[i] - self.pdl[i]).max(atr);
            ((self.closes[i] - self.pdl[i]) / span - 0.5).clamp(-3.0, 3.0)
        } else {
            0.0
        };
        let fvg_b = self.fvg_bias[i];

        let b = &bars[i];
        let prev = &bars[i - 1];
        let bull_eng = b.close > b.open && b.close > prev.high && b.low <= prev.low;
        let bear_eng = b.close < b.open && b.close < prev.low && b.high >= prev.high;
        let eng_wick = if bull_eng {
            1.0
        } else if bear_eng {
            -1.0
        } else {
            let upper = b.high - b.open.max(b.close);
            let lower = b.open.min(b.close) - b.low;
            (lower - upper) / range
        };

        let e50_200 = ((self.ema50[i] - self.ema200[i]) / atr).clamp(-8.0, 8.0);
        let d_ema200 = ((self.closes[i] - self.ema200[i]) / atr).clamp(-8.0, 8.0);

        let mut hh20 = f64::NEG_INFINITY;
        let mut ll20 = f64::INFINITY;
        for k in (i - 20)..=i {
            if bars[k].high > hh20 {
                hh20 = bars[k].high;
            }
            if bars[k].low < ll20 {
                ll20 = bars[k].low;
            }
        }
        let d20 = (self.closes[i] - ll20) / (hh20 - ll20).max(atr) - 0.5;

        let mut hh50 = f64::NEG_INFINITY;
        let mut ll50 = f64::INFINITY;
        for k in i.saturating_sub(49)..=i {
            if bars[k].high > hh50 {
                hh50 = bars[k].high;
            }
            if bars[k].low < ll50 {
                ll50 = bars[k].low;
            }
        }
        let d50 = (self.closes[i] - ll50) / (hh50 - ll50).max(atr) - 0.5;

        let h_u = ((bars[i].time.rem_euclid(86_400)) / 3600) as u32;
        let sess_n = if (7..17).contains(&h_u) {
            1.0
        } else if (17..21).contains(&h_u) {
            0.0
        } else {
            -1.0
        };
        let mom_acc = (r4 - r16 * 0.25).clamp(-6.0, 6.0);
        let rng_exp = (range / atr - 1.0).clamp(-2.0, 4.0);
        let vwap_sign = if self.closes[i] > self.vwap[i] {
            1.0
        } else if self.closes[i] < self.vwap[i] {
            -1.0
        } else {
            0.0
        };
        let vwap_mom = (vwap_sign * r4).clamp(-6.0, 6.0);

        Some([
            r1,
            r4,
            r16,
            ((self.closes[i] - self.ema21[i]) / atr).clamp(-8.0, 8.0),
            (rsi - 50.0) / 50.0,
            body_pol,
            (hour / 23.0) * 2.0 - 1.0,
            ibs,
            e9_21,
            e21_50,
            d_vwap,
            flow3,
            vol_reg,
            pd_pos,
            fvg_b,
            eng_wick,
            e50_200,
            d_ema200,
            d20,
            d50,
            sess_n,
            mom_acc,
            rng_exp,
            vwap_mom,
        ])
    }
}

/// Features known at the close of `i`. None until the averages have warmed up.
pub fn features_at(bars: &[Bar], i: usize) -> Option<[f64; FEATURES]> {
    if i < 21 || i >= bars.len() {
        return None;
    }
    let pre = Precomputed::build(&bars[..=i]);
    pre.features_at(&bars[..=i], i)
}

pub fn samples_from_bars(bars: &[Bar]) -> Vec<Sample> {
    if bars.len() <= 21 + HORIZON {
        return Vec::new();
    }
    let pre = Precomputed::build(bars);
    let mut out = Vec::with_capacity(bars.len() - 21 - HORIZON);
    for i in 21..bars.len() - HORIZON {
        let Some(features) = pre.features_at(bars, i) else {
            continue;
        };
        let atr = pre.atr[i];
        if !(atr.is_finite() && atr > 0.0) {
            continue;
        }
        let forward = (bars[i + HORIZON].close - bars[i].close) / atr;
        out.push(Sample {
            features,
            label: Label::from_return(forward),
        });
    }
    out
}

fn logloss(p: [f64; CLASSES], y: usize) -> f64 {
    -p[y].max(1e-12).ln()
}

impl TradeModel {
    pub fn fit(samples: &[Sample]) -> Result<Self, String> {
        if samples.len() < 60 {
            return Err(format!(
                "need at least 60 labelled bars, got {}",
                samples.len()
            ));
        }
        let cut = (samples.len() as f64 * 0.7) as usize;
        let cut = cut.clamp(40, samples.len() - 15);
        let train = &samples[..cut];
        let hold = &samples[cut..];
        let mut mean = [0.0; FEATURES];
        let n = train.len() as f64;
        for s in train {
            for j in 0..FEATURES {
                mean[j] += s.features[j] / n;
            }
        }
        let mut var = [0.0; FEATURES];
        for s in train {
            for j in 0..FEATURES {
                var[j] += (s.features[j] - mean[j]).powi(2) / n;
            }
        }
        let std: Vec<f64> = var.iter().map(|v| v.sqrt().max(1e-3)).collect();
        let mean_v = mean.to_vec();
        let train_norm: Vec<([f64; FEATURES], usize)> = train
            .iter()
            .map(|s| {
                let mut x = [0.0; FEATURES];
                for j in 0..FEATURES {
                    x[j] = (s.features[j] - mean_v[j]) / std[j];
                }
                (x, s.label.index())
            })
            .collect();
        let mut w = vec![0.0; CLASSES * FEATURES];
        let mut b = vec![0.0; CLASSES];
        let lr = 0.12;
        let l2 = 2e-3;
        for _ in 0..250 {
            let mut gw = [0.0; CLASSES * FEATURES];
            let mut gb = [0.0; CLASSES];
            for &(x, y) in &train_norm {
                let mut z = [0.0; CLASSES];
                for c in 0..CLASSES {
                    z[c] = b[c];
                    for j in 0..FEATURES {
                        z[c] += w[c * FEATURES + j] * x[j];
                    }
                }
                let p = sigmoid_stable(&z);
                for c in 0..CLASSES {
                    let err = p[c] - if c == y { 1.0 } else { 0.0 };
                    gb[c] += err / n;
                    for j in 0..FEATURES {
                        gw[c * FEATURES + j] += err * x[j] / n;
                    }
                }
            }
            for c in 0..CLASSES {
                b[c] -= lr * gb[c];
                for j in 0..FEATURES {
                    let i = c * FEATURES + j;
                    w[i] -= lr * (gw[i] + l2 * w[i]);
                }
            }
        }
        let model = TradeModel {
            mean: mean_v,
            std,
            weights: w,
            bias: b,
            w1: Vec::new(),
            b1: Vec::new(),
            w2: Vec::new(),
            b2: Vec::new(),
            w3: Vec::new(),
            b3: Vec::new(),
            profile: "logistic".into(),
            symbols: Vec::new(),
            device: "cpu".into(),
            feature_version: 3,
            holdout_pf: 0.0,
            holdout_calls: 0,
            holdout_net_r: 0.0,
            samples: train.len(),
            holdout: hold.len(),
            holdout_logloss: 0.0,
            baseline_logloss: 0.0,
            walk_forward: None,
            nexus: None,
            gate_prob: None,
            gate_gap: None,
        };
        let mut counts = [0.0; CLASSES];
        for s in train {
            counts[s.label.index()] += 1.0;
        }
        let base: [f64; CLASSES] = {
            let t = counts.iter().sum::<f64>().max(1.0);
            [counts[0] / t, counts[1] / t, counts[2] / t]
        };
        let mut hold_loss = 0.0;
        let mut base_loss = 0.0;
        for s in hold {
            hold_loss += logloss(model.predict_raw(&s.features), s.label.index());
            base_loss += logloss(base, s.label.index());
        }
        let hold_loss = hold_loss / hold.len() as f64;
        let base_loss = base_loss / hold.len() as f64;
        if !(hold_loss < base_loss - 1e-3) {
            return Err(format!(
                "holdout logloss {hold_loss:.3} did not beat the base rate {base_loss:.3}"
            ));
        }
        Ok(TradeModel {
            holdout_logloss: hold_loss,
            baseline_logloss: base_loss,
            walk_forward: None,
            ..model
        })
    }

    pub fn fit_bars(bars: &[Bar]) -> Result<Self, String> {
        Self::fit(&samples_from_bars(bars))
    }

    pub fn load_installed(profile: &str) -> Option<Self> {
        let name = if profile == "scalp" { "scalp" } else { "swing" };
        let mut paths = Vec::with_capacity(2);
        if let Ok(dir) =
            std::env::var("TALYON_MODELS_DIR").or_else(|_| std::env::var("GD_MODELS_DIR"))
        {
            let trimmed = dir.trim();
            if !trimmed.is_empty() {
                paths.push(std::path::PathBuf::from(trimmed).join(format!("{name}.json")));
            }
        }
        paths.push(std::path::PathBuf::from(format!("data/models/{name}.json")));
        for path in paths {
            let Ok(raw) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(model) = serde_json::from_str::<Self>(&raw) else {
                continue;
            };
            if model.samples > 0 && model.holdout_logloss < model.baseline_logloss {
                return Some(model);
            }
        }
        None
    }

    fn predict_raw(&self, features: &[f64; FEATURES]) -> [f64; CLASSES] {
        self.predict_raw_with_seq(features, None)
    }

    fn predict_raw_with_seq(
        &self,
        features: &[f64; FEATURES],
        seq: Option<&[[f64; crate::nexus_kernel::SEQ_BAR_FEATURES]]>,
    ) -> [f64; CLASSES] {
        let feat_n = self.mean.len();
        if feat_n == 0 || feat_n > FEATURES || self.std.len() != feat_n {
            return [1.0 / 3.0; CLASSES];
        }
        let mut x = vec![0.0; feat_n];
        for j in 0..feat_n {
            x[j] = ((features[j] - self.mean[j]) / self.std[j].max(1e-3)).clamp(-8.0, 8.0);
        }
        // Nexus v4/v5 (Dory 2.0 Temporal GDP + ELR + DeepSeek Engram + TokenSpeed FSM) path
        if let Some(nexus) = self.nexus.as_ref().filter(|n| n.is_valid()) {
            return nexus.predict_elastic_with_seq(&x, seq, None).probs;
        }
        // 2-hidden-layer MLP (v3: feat_n -> H1 -> H2 -> C)
        if !self.w1.is_empty()
            && !self.b1.is_empty()
            && !self.w2.is_empty()
            && !self.b2.is_empty()
            && !self.w3.is_empty()
            && !self.b3.is_empty()
        {
            let h1_n = self.b1.len();
            let h2_n = self.b2.len();
            if self.w1.len() != h1_n * feat_n
                || self.w2.len() != h2_n * h1_n
                || self.w3.len() != CLASSES * h2_n
                || self.b3.len() != CLASSES
            {
                return [1.0 / 3.0; CLASSES];
            }
            let mut h1 = vec![0.0; h1_n];
            for i in 0..h1_n {
                let mut z = self.b1[i];
                for j in 0..feat_n {
                    z += self.w1[i * feat_n + j] * x[j];
                }
                h1[i] = z.max(0.0);
            }
            let mut h2 = vec![0.0; h2_n];
            for i in 0..h2_n {
                let mut z = self.b2[i];
                for j in 0..h1_n {
                    z += self.w2[i * h1_n + j] * h1[j];
                }
                h2[i] = z.max(0.0);
            }
            let mut z = [0.0; CLASSES];
            for c in 0..CLASSES {
                z[c] = self.b3[c];
                for i in 0..h2_n {
                    z[c] += self.w3[c * h2_n + i] * h2[i];
                }
            }
            return sigmoid_stable(&z);
        }
        // 1-hidden-layer MLP (v1/v2: feat_n -> H1 -> C)
        if !self.w1.is_empty() && !self.b1.is_empty() && !self.w2.is_empty() && !self.b2.is_empty()
        {
            let hidden_n = self.b1.len();
            if self.w1.len() != hidden_n * feat_n
                || self.w2.len() != CLASSES * hidden_n
                || self.b2.len() != CLASSES
            {
                return [1.0 / 3.0; CLASSES];
            }
            let mut hidden = vec![0.0; hidden_n];
            for i in 0..hidden_n {
                let mut z = self.b1[i];
                for j in 0..feat_n {
                    z += self.w1[i * feat_n + j] * x[j];
                }
                hidden[i] = z.max(0.0);
            }
            let mut z = [0.0; CLASSES];
            for c in 0..CLASSES {
                z[c] = self.b2[c];
                for i in 0..hidden_n {
                    z[c] += self.w2[c * hidden_n + i] * hidden[i];
                }
            }
            return sigmoid_stable(&z);
        }
        // Logistic regression fallback
        if self.weights.len() != CLASSES * feat_n {
            return [1.0 / 3.0; CLASSES];
        }
        let mut z = [0.0; CLASSES];
        for c in 0..CLASSES {
            z[c] = self.bias.get(c).copied().unwrap_or(0.0);
            for j in 0..feat_n {
                z[c] += self.weights[c * feat_n + j] * x[j];
            }
        }
        sigmoid_stable(&z)
    }

    pub fn predict(&self, features: &[f64; FEATURES]) -> Probabilities {
        let p = self.predict_raw(features);
        Probabilities {
            p_buy: p[0],
            p_sell: p[1],
            p_flat: p[2],
        }
    }

    pub fn predict_bars(&self, bars: &[Bar]) -> Option<Probabilities> {
        let i = bars.len().checked_sub(1)?;
        let f = features_at(bars, i)?;
        let needs_seq = self.nexus.as_ref().map_or(false, |n| {
            n.temporal_gdp.is_some()
                || n.temporal_engram.is_some()
                || n.extra_members
                    .iter()
                    .any(|m| m.temporal_gdp.is_some() || m.temporal_engram.is_some())
        });
        let p = if needs_seq {
            let seq = crate::nexus_kernel::extract_bar_sequence(bars, 0, 8);
            self.predict_raw_with_seq(&f, Some(&seq))
        } else {
            self.predict_raw(&f)
        };
        Some(Probabilities {
            p_buy: p[0],
            p_sell: p[1],
            p_flat: p[2],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(x0: f64, label: Label) -> Sample {
        let mut features = [0.0; FEATURES];
        features[0] = x0;
        Sample { features, label }
    }

    #[test]
    fn separable_history_beats_the_base_rate_and_calls_the_holdout() {
        let mut samples = Vec::new();
        for i in 0..180 {
            let (x, label) = match i % 3 {
                0 => (1.2, Label::Buy),
                1 => (-1.2, Label::Sell),
                _ => (0.0, Label::Flat),
            };
            samples.push(sample(x, label));
        }
        let model = TradeModel::fit(&samples).expect("a separable series must train");
        assert!(model.holdout_logloss < model.baseline_logloss);
        let buy = model.predict(&sample(1.2, Label::Buy).features);
        let sell = model.predict(&sample(-1.2, Label::Sell).features);
        assert!(buy.p_buy > buy.p_sell && buy.p_buy > buy.p_flat);
        assert!(sell.p_sell > sell.p_buy && sell.p_sell > sell.p_flat);
    }

    #[test]
    fn too_few_bars_is_refused() {
        let err = TradeModel::fit(&vec![sample(1.0, Label::Buy); 10]).unwrap_err();
        assert!(err.contains("60"));
    }

    #[test]
    fn an_uptrend_labels_buys_without_using_the_future_bar() {
        let bars: Vec<Bar> = (0..80)
            .map(|i| {
                let c = 100.0 + i as f64;
                Bar {
                    time: 1_700_000_000 + i * 3600,
                    open: c - 0.4,
                    high: c + 0.2,
                    low: c - 0.6,
                    close: c,
                    volume: 1.0,
                }
            })
            .collect();
        let samples = samples_from_bars(&bars);
        assert!(samples.len() > 40);
        let buys = samples.iter().filter(|s| s.label == Label::Buy).count();
        assert!(buys > samples.len() / 2);
        let early = features_at(&bars, 30).unwrap();
        let early_again = features_at(&bars[..31], 30).unwrap();
        assert_eq!(early, early_again);
    }

    #[test]
    fn two_layer_mlp_and_legacy_8_feature_both_predict_valid_probabilities() {
        let m2 = TradeModel {
            mean: vec![0.0; FEATURES],
            std: vec![1.0; FEATURES],
            weights: Vec::new(),
            bias: Vec::new(),
            w1: vec![0.1; 4 * FEATURES],
            b1: vec![0.0; 4],
            w2: vec![0.2; 2 * 4],
            b2: vec![0.0; 2],
            w3: vec![1.0, 0.0, -1.0, 0.0, 0.0, 0.5],
            b3: vec![0.1, -0.1, 0.0],
            profile: "swing".into(),
            symbols: vec!["XAUUSD".into()],
            device: "test".into(),
            feature_version: 3,
            holdout_pf: 1.2,
            holdout_calls: 100,
            holdout_net_r: 15.0,
            samples: 1000,
            holdout: 300,
            holdout_logloss: 0.9,
            baseline_logloss: 1.0,
            walk_forward: None,
            nexus: None,
            gate_prob: None,
            gate_gap: None,
        };
        let p = m2.predict(&[0.5; FEATURES]);
        let sum = p.p_buy + p.p_sell + p.p_flat;
        assert!((sum - 1.0).abs() < 1e-9);
        assert!(p.p_buy > p.p_sell);

        // Legacy 8-feature 1-hidden-layer model still works cleanly
        let legacy = TradeModel {
            mean: vec![0.0; 8],
            std: vec![1.0; 8],
            weights: Vec::new(),
            bias: Vec::new(),
            w1: vec![0.2; 4 * 8],
            b1: vec![0.0; 4],
            w2: vec![0.5; 3 * 4],
            b2: vec![0.3, -0.1, 0.0],
            w3: Vec::new(),
            b3: Vec::new(),
            profile: "swing".into(),
            symbols: Vec::new(),
            device: "legacy".into(),
            feature_version: 1,
            holdout_pf: 0.0,
            holdout_calls: 0,
            holdout_net_r: 0.0,
            samples: 1000,
            holdout: 300,
            holdout_logloss: 0.96,
            baseline_logloss: 0.97,
            walk_forward: None,
            nexus: None,
            gate_prob: None,
            gate_gap: None,
        };
        let pl = legacy.predict(&[0.2; FEATURES]);
        assert!(((pl.p_buy + pl.p_sell + pl.p_flat) - 1.0).abs() < 1e-9);
    }
}
