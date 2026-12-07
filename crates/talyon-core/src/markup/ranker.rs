//! A tiny on-device ranker for trend-line candidates: logistic regression over
//! the six line features. Default weights encode the obvious prior (more
//! touches good, violations bad, recent good); training from the user's
//! keep/delete/manual labels replaces them.

use super::label::Label;
use super::trendlines::TrendLine;
use crate::model::{Bar, SymbolSpec};
use serde::{Deserialize, Serialize};

pub const FEATURES: usize = 6;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ranker {
    pub weights: Vec<f64>,
    pub bias: f64,
    /// Number of labels the weights were trained on (0 = default prior).
    #[serde(default)]
    pub samples: usize,
}

impl Default for Ranker {
    fn default() -> Self {
        Self::default_weights()
    }
}

fn sigmoid(z: f64) -> f64 {
    1.0 / (1.0 + (-z).exp())
}

impl Ranker {
    pub fn default_weights() -> Self {
        // [touches, violations, span_frac, recency_frac, slope_atr, is_support]
        Self {
            weights: vec![0.6, -1.2, 1.0, 1.5, 0.0, 0.0],
            bias: -1.5,
            samples: 0,
        }
    }

    pub fn score(&self, features: &[f64]) -> f64 {
        if features.len() != self.weights.len() {
            return 0.0;
        }
        let z = self.bias
            + features
                .iter()
                .zip(&self.weights)
                .map(|(f, w)| f * w)
                .sum::<f64>();
        sigmoid(z)
    }

    /// Batch gradient descent with L2. Features are standardised internally
    /// using the training set's mean/std and the learned weights folded back,
    /// so `score` keeps taking raw features.
    pub fn train(labels: &[Label], epochs: usize, lr: f64) -> Ranker {
        let rows: Vec<&Label> = labels
            .iter()
            .filter(|l| l.features.len() == FEATURES)
            .collect();
        if rows.len() < 4 {
            return Ranker::default_weights();
        }
        let n = rows.len() as f64;
        let mut mean = vec![0.0; FEATURES];
        let mut std = vec![0.0; FEATURES];
        for l in &rows {
            for (j, f) in l.features.iter().enumerate() {
                mean[j] += f / n;
            }
        }
        for l in &rows {
            for (j, f) in l.features.iter().enumerate() {
                std[j] += (f - mean[j]).powi(2) / n;
            }
        }
        for s in std.iter_mut() {
            *s = s.sqrt().max(1e-6);
        }
        let mut w = vec![0.0; FEATURES];
        let mut b = 0.0;
        let l2 = 1e-3;
        for _ in 0..epochs {
            let mut gw = vec![0.0; FEATURES];
            let mut gb = 0.0;
            for l in &rows {
                let x: Vec<f64> = l
                    .features
                    .iter()
                    .enumerate()
                    .map(|(j, f)| (f - mean[j]) / std[j])
                    .collect();
                let p = sigmoid(b + x.iter().zip(&w).map(|(a, c)| a * c).sum::<f64>());
                let err = p - if l.positive { 1.0 } else { 0.0 };
                for j in 0..FEATURES {
                    gw[j] += err * x[j] / n;
                }
                gb += err / n;
            }
            for j in 0..FEATURES {
                w[j] -= lr * (gw[j] + l2 * w[j]);
            }
            b -= lr * gb;
        }
        // fold standardisation into raw-feature weights
        let mut raw_w = vec![0.0; FEATURES];
        let mut raw_b = b;
        for j in 0..FEATURES {
            raw_w[j] = w[j] / std[j];
            raw_b -= w[j] * mean[j] / std[j];
        }
        Ranker {
            weights: raw_w,
            bias: raw_b,
            samples: rows.len(),
        }
    }

    /// Self-supervised labels: a candidate line is "good" when, after its
    /// second anchor, price respected it (touched without closing through) at
    /// least twice more before any close-through. Lets the ranker start with
    /// data-driven weights before the user has kept or deleted anything.
    pub fn bootstrap(symbol: &str, timeframe: &str, bars: &[Bar], spec: &SymbolSpec) -> Vec<Label> {
        use super::{atr, swings, trend_lines};
        let _ = spec;
        if bars.len() < 60 {
            return vec![];
        }
        let horizon = 200usize;
        let mut out = Vec::new();
        let step = (bars.len() / 8).max(30);
        let mut end = 60;
        while end + 5 < bars.len() {
            let past = &bars[..end];
            let a = atr(past, 14);
            let sw = swings(past, 3, 3);
            for (k, line) in trend_lines(past, &sw, a, 12).into_iter().enumerate() {
                let tol = a * 0.25;
                let future = &bars[end..bars.len().min(end + horizon)];
                let mut respects = 0;
                let mut broke = false;
                for (j, bar) in future.iter().enumerate() {
                    let idx = (end + j) as f64;
                    let v = line.value_at(idx);
                    let support = line.kind == "support";
                    let extreme = if support { bar.low } else { bar.high };
                    let through = if support {
                        bar.close < v - tol
                    } else {
                        bar.close > v + tol
                    };
                    if through {
                        broke = true;
                        break;
                    }
                    if (extreme - v).abs() <= tol {
                        respects += 1;
                    }
                }
                out.push(Label {
                    id: format!("boot:{symbol}:{timeframe}:{end}:{k}"),
                    symbol: symbol.into(),
                    timeframe: timeframe.into(),
                    kind: "bootstrap".into(),
                    features: line.features.clone(),
                    positive: respects >= 2 && !broke,
                    created_ms: 0,
                });
            }
            end += step;
        }
        out
    }

    pub fn rank(&self, lines: &mut [TrendLine]) {
        for l in lines.iter_mut() {
            l.score = self.score(&l.features);
        }
        lines.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markup::testbars::*;

    fn label(features: Vec<f64>, positive: bool) -> Label {
        Label {
            id: String::new(),
            symbol: "X".into(),
            timeframe: "M5".into(),
            kind: "keep".into(),
            features,
            positive,
            created_ms: 0,
        }
    }

    #[test]
    fn default_prior_prefers_touches_over_violations() {
        let r = Ranker::default_weights();
        let good = r.score(&[4.0, 0.0, 0.5, 0.9, 0.0, 1.0]);
        let bad = r.score(&[2.0, 3.0, 0.1, 0.2, 0.0, 1.0]);
        assert!(good > bad);
        assert_eq!(r.score(&[1.0]), 0.0);
    }

    #[test]
    fn training_learns_separable_labels() {
        // positives: many touches, no violations; negatives: the reverse
        let mut labels = Vec::new();
        for i in 0..20 {
            let t = 3.0 + (i % 4) as f64;
            labels.push(label(vec![t, 0.0, 0.5, 0.8, 0.1, 1.0], true));
            labels.push(label(
                vec![2.0, 2.0 + (i % 3) as f64, 0.4, 0.3, 0.1, 0.0],
                false,
            ));
        }
        let r = Ranker::train(&labels, 400, 0.5);
        assert_eq!(r.samples, 40);
        assert!(r.score(&[5.0, 0.0, 0.5, 0.8, 0.1, 1.0]) > 0.8);
        assert!(r.score(&[2.0, 3.0, 0.4, 0.3, 0.1, 0.0]) < 0.2);
        // too few labels → default
        assert_eq!(
            Ranker::train(&labels[..2], 10, 0.1),
            Ranker::default_weights()
        );
    }

    #[test]
    fn bootstrap_produces_labels_on_trending_bars() {
        let bars = from_path(&zigzag(100.0, 1.0, 8, 4, 40));
        let labels = Ranker::bootstrap("XAUUSD", "M5", &bars, &SymbolSpec::xauusd());
        assert!(!labels.is_empty());
        assert!(labels.iter().any(|l| l.positive));
        assert!(labels.iter().all(|l| l.features.len() == FEATURES));
    }
}
