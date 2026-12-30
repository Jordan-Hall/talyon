//! **Dory-Learner Dual-Loop** — Pure-Rust Continual Learning & Iterative Refinement Engine.
//!
//! Combines two complementary loops with zero external dependencies (`serde` + `serde_json` only,
//! WASM & Mobile ready, strictly causal):
//!
//! 1. **Outer Continual-Learning Loop ([`LearnerMemoryGraph`], inspired by Supermemory Learner-1):**
//!    - **Ingest:** Records strictly settled trades (`exit_ts <= now_ts`) with `(symbol, session,
//!      vol_regime)` keys and compact 8-dim market-state fingerprints.
//!    - **Dream / Consolidate (`dream`):** Decays older evidence exponentially, clusters nearby
//!      episodes into bounded [`RegimeNode`]s, resolves regime contradictions (when recent outcomes
//!      invert an older node's expectancy), and prunes stale/low-support nodes to prevent bloat.
//!    - **Inject (`retrieve_context`):** Retrieves top-k consolidated regime memories for the live
//!      bar and returns a bounded, sign-equivariant [`MemoryContext`].
//!
//! 2. **Inner Inference Refinement Loop ([`dory_learner_refine`], inspired by Dory 2.0):**
//!    - Runs `1..=max_loops` damped residual refinement passes over base model probabilities
//!      `[p_buy, p_sell, p_wait]` conditioned on [`MemoryContext`], with early exit on convergence,
//!      exact BUY/SELL sign equivariance, and automatic slippage/regime-shift abstention.

use serde::{Deserialize, Serialize};

/// Compact 8-dimensional normalized market-state fingerprint for associative regime lookup.
pub const FINGERPRINT_DIM: usize = 8;

/// A single strictly settled trade outcome ingested into the episodic buffer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LearnerEpisode {
    pub symbol: String,
    /// Discrete session bucket (0 = Asia, 1 = London, 2 = NY, 3 = Roll/Off-hours).
    pub session_bucket: u8,
    /// Discrete volatility regime bucket (0 = compressed, 1 = normal, 2 = expanded, 3 = extreme).
    pub vol_bucket: u8,
    /// Trade direction: `+1` for BUY/LONG, `-1` for SELL/SHORT.
    pub side: i8,
    /// Realized net return in R after real spread/commission/slippage.
    pub realized_r: f64,
    /// Realized execution slippage/spread drag in R (>= 0.0).
    pub slippage_r: f64,
    /// Unix timestamp (seconds) when the trade settled (must be `<= current_bar_ts`).
    pub exit_ts: i64,
    /// Normalized 8-dim causal market-state fingerprint at entry.
    pub fingerprint: [f32; FINGERPRINT_DIM],
}

/// Consolidated memory node stored in the bounded regime graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegimeNode {
    pub symbol: String,
    pub session_bucket: u8,
    pub vol_bucket: u8,
    pub centroid: [f32; FINGERPRINT_DIM],
    /// Decayed effective count of settled long/short trades in this cluster.
    pub long_weight: f64,
    pub short_weight: f64,
    /// Exponentially weighted mean R for longs and shorts in this regime cluster.
    pub long_mean_r: f64,
    pub short_mean_r: f64,
    /// Exponentially weighted mean realized slippage/cost drag in R.
    pub mean_slippage_r: f64,
    /// Contradiction/inversion counter bumped when recent episodes flip sign vs historical mean.
    pub contradiction_score: f64,
    pub last_updated_ts: i64,
}

impl RegimeNode {
    #[inline]
    pub fn total_weight(&self) -> f64 {
        self.long_weight + self.short_weight
    }
}

/// Compressed memory context injected into the inner Dory refinement loop at inference time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct MemoryContext {
    /// Expected memory-adjusted edge bias for BUY (clamped to `[-1.5, 1.5]` R).
    pub buy_bias_r: f64,
    /// Expected memory-adjusted edge bias for SELL (clamped to `[-1.5, 1.5]` R).
    pub sell_bias_r: f64,
    /// Expected execution slippage drag in R (`>= 0.0`).
    pub expected_slippage_r: f64,
    /// Trust weight in `[0.0, 1.0]` based on effective support and contradiction decay.
    pub regime_trust: f64,
    /// Total similarity-weighted trade support backing this retrieval.
    pub effective_support: f64,
    /// True if recent outcomes inverted historical expectations in this regime cluster.
    pub regime_shift_detected: bool,
}

impl MemoryContext {
    /// Mirror sign for exact BUY <-> SELL equivariance testing and symmetric augmentation.
    #[inline]
    #[must_use]
    pub const fn mirror_sign(self) -> Self {
        Self {
            buy_bias_r: self.sell_bias_r,
            sell_bias_r: self.buy_bias_r,
            ..self
        }
    }
}

/// Configuration for the outer Learner-1 memory consolidation loop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LearnerConfig {
    /// Exponential half-life in days for decaying older regime statistics.
    pub half_life_days: f64,
    /// Minimum cosine similarity in `[0.0, 1.0]` to merge an episode into an existing node.
    pub merge_cosine_threshold: f64,
    /// Maximum consolidated nodes retained after dreaming (prevents unbounded growth).
    pub max_nodes: usize,
    /// Minimum decayed weight to survive pruning.
    pub min_prune_weight: f64,
    /// Effective trade count at which `regime_trust` saturates toward `1.0`.
    pub trust_saturation_trades: f64,
    /// Learning rate for updating a node when recent outcomes contradict historical mean.
    pub contradiction_fast_alpha: f64,
}

impl Default for LearnerConfig {
    fn default() -> Self {
        Self {
            half_life_days: 21.0,
            merge_cosine_threshold: 0.72,
            max_nodes: 256,
            min_prune_weight: 0.25,
            trust_saturation_trades: 12.0,
            contradiction_fast_alpha: 0.45,
        }
    }
}

/// Outer continual-learning memory graph with episodic ingestion and periodic dreaming.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LearnerMemoryGraph {
    pub config: LearnerConfig,
    pub episodes: Vec<LearnerEpisode>,
    pub nodes: Vec<RegimeNode>,
    pub last_dream_ts: i64,
    pub total_dreams: u64,
}

/// Output of the inner Dory-Learner iterative refinement loop.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RefinedDecision {
    /// Refined `[p_buy, p_sell, p_wait]` summing to `1.0`.
    pub probs: [f64; 3],
    /// Number of inner refinement iterations actually executed (`1..=max_loops`).
    pub loops_used: usize,
    /// Whether memory actively shifted or gated the base distribution.
    pub memory_applied: bool,
}

fn l2_norm(v: &[f32; FINGERPRINT_DIM]) -> f64 {
    let mut s = 0.0f64;
    for &x in v {
        let xf = f64::from(x);
        if xf.is_finite() {
            s += xf * xf;
        }
    }
    s.sqrt()
}

fn cosine_sim(a: &[f32; FINGERPRINT_DIM], b: &[f32; FINGERPRINT_DIM]) -> f64 {
    let na = l2_norm(a);
    let nb = l2_norm(b);
    if na <= 1e-9 || nb <= 1e-9 {
        return 0.0;
    }
    let mut dot = 0.0f64;
    for i in 0..FINGERPRINT_DIM {
        let ai = f64::from(a[i]);
        let bi = f64::from(b[i]);
        if ai.is_finite() && bi.is_finite() {
            dot += ai * bi;
        }
    }
    (dot / (na * nb)).clamp(-1.0, 1.0)
}

fn normalize_symbol(sym: &str) -> String {
    sym.trim().to_ascii_uppercase()
}

impl LearnerMemoryGraph {
    /// Create a new empty memory graph with the given configuration.
    #[must_use]
    pub fn new(config: LearnerConfig) -> Self {
        Self {
            config,
            episodes: Vec::new(),
            nodes: Vec::new(),
            last_dream_ts: 0,
            total_dreams: 0,
        }
    }

    /// Strictly causal ingestion: only accepts finite, already-settled episodes (`exit_ts <= now_ts`).
    pub fn ingest_settled_trade(&mut self, mut ep: LearnerEpisode, now_ts: i64) -> bool {
        if ep.exit_ts <= 0 || ep.exit_ts > now_ts {
            return false;
        }
        if ep.side != 1 && ep.side != -1 {
            return false;
        }
        if !ep.realized_r.is_finite() || !ep.slippage_r.is_finite() || ep.slippage_r < 0.0 {
            return false;
        }
        ep.symbol = normalize_symbol(&ep.symbol);
        if ep.symbol.is_empty() {
            return false;
        }
        ep.realized_r = ep.realized_r.clamp(-5.0, 10.0);
        ep.slippage_r = ep.slippage_r.clamp(0.0, 3.0);
        for x in &mut ep.fingerprint {
            if !x.is_finite() {
                *x = 0.0;
            } else {
                *x = x.clamp(-5.0, 5.0);
            }
        }
        self.episodes.push(ep);
        true
    }

    /// Run a Learner-1 style **dreaming / consolidation** cycle at `now_ts`.
    ///
    /// Decays existing nodes, folds buffered settled episodes into matching regime clusters,
    /// detects & resolves sign contradictions (regime shifts), and prunes stale/excess nodes.
    /// Returns the number of episodes consolidated.
    pub fn dream(&mut self, now_ts: i64) -> usize {
        let half_life_secs = (self.config.half_life_days.max(1.0)) * 86_400.0;
        let ln2 = std::f64::consts::LN_2;

        // 1. Decay existing consolidated nodes smoothly toward zero.
        for node in &mut self.nodes {
            if now_ts > node.last_updated_ts && node.last_updated_ts > 0 {
                let dt = (now_ts - node.last_updated_ts) as f64;
                let decay = (-ln2 * dt / half_life_secs).exp();
                node.long_weight *= decay;
                node.short_weight *= decay;
                node.contradiction_score *= decay;
                node.last_updated_ts = now_ts;
            }
        }

        // 2. Consolidate strictly settled episodes (`exit_ts <= now_ts`) in chronological order.
        let mut eligible = Vec::new();
        let mut future = Vec::new();
        for ep in self.episodes.drain(..) {
            if ep.exit_ts <= now_ts {
                eligible.push(ep);
            } else {
                future.push(ep);
            }
        }
        self.episodes = future;
        eligible.sort_by_key(|e| e.exit_ts);
        let consolidated = eligible.len();

        for ep in eligible {
            let age_secs = (now_ts - ep.exit_ts).max(0) as f64;
            let ep_w = (-ln2 * age_secs / half_life_secs).exp();

            // Find best matching regime node (same symbol + session + vol bucket, highest cosine).
            let mut best_idx: Option<usize> = None;
            let mut best_sim = self.config.merge_cosine_threshold;
            for (idx, n) in self.nodes.iter().enumerate() {
                if n.symbol == ep.symbol
                    && n.session_bucket == ep.session_bucket
                    && n.vol_bucket == ep.vol_bucket
                {
                    let sim = cosine_sim(&n.centroid, &ep.fingerprint);
                    if sim >= best_sim {
                        best_sim = sim;
                        best_idx = Some(idx);
                    }
                }
            }

            if let Some(idx) = best_idx {
                let n = &mut self.nodes[idx];
                let old_total = n.total_weight().max(1e-6);
                let prev_mean = if ep.side > 0 {
                    n.long_mean_r
                } else {
                    n.short_mean_r
                };
                let prev_side_w = if ep.side > 0 {
                    n.long_weight
                } else {
                    n.short_weight
                };

                // Detect sign contradiction (established regime flipped direction).
                let contradicts = prev_side_w >= 2.0
                    && prev_mean.abs() >= 0.08
                    && (prev_mean * ep.realized_r) < -0.02;

                if contradicts {
                    let alpha = self.config.contradiction_fast_alpha.clamp(0.15, 0.85);
                    n.contradiction_score = (n.contradiction_score + 1.0).min(10.0);
                    if ep.side > 0 {
                        n.long_mean_r = (1.0 - alpha) * n.long_mean_r + alpha * ep.realized_r;
                        n.long_weight = (n.long_weight * 0.65) + ep_w;
                    } else {
                        n.short_mean_r = (1.0 - alpha) * n.short_mean_r + alpha * ep.realized_r;
                        n.short_weight = (n.short_weight * 0.65) + ep_w;
                    }
                } else {
                    n.contradiction_score *= 0.85;
                    if ep.side > 0 {
                        let nw = n.long_weight + ep_w;
                        n.long_mean_r =
                            (n.long_mean_r * n.long_weight + ep.realized_r * ep_w) / nw.max(1e-9);
                        n.long_weight = nw;
                    } else {
                        let nw = n.short_weight + ep_w;
                        n.short_mean_r =
                            (n.short_mean_r * n.short_weight + ep.realized_r * ep_w) / nw.max(1e-9);
                        n.short_weight = nw;
                    }
                }

                // Update slippage estimate and centroid.
                let new_total = n.total_weight().max(1e-6);
                n.mean_slippage_r =
                    (n.mean_slippage_r * old_total + ep.slippage_r * ep_w) / new_total;
                let mix = (ep_w / new_total).clamp(0.02, 0.5) as f32;
                for i in 0..FINGERPRINT_DIM {
                    n.centroid[i] = n.centroid[i] * (1.0 - mix) + ep.fingerprint[i] * mix;
                }
                n.last_updated_ts = now_ts.max(n.last_updated_ts);
            } else {
                let (lw, sw, lm, sm) = if ep.side > 0 {
                    (ep_w, 0.0, ep.realized_r, 0.0)
                } else {
                    (0.0, ep_w, 0.0, ep.realized_r)
                };
                self.nodes.push(RegimeNode {
                    symbol: ep.symbol,
                    session_bucket: ep.session_bucket,
                    vol_bucket: ep.vol_bucket,
                    centroid: ep.fingerprint,
                    long_weight: lw,
                    short_weight: sw,
                    long_mean_r: lm,
                    short_mean_r: sm,
                    mean_slippage_r: ep.slippage_r,
                    contradiction_score: 0.0,
                    last_updated_ts: now_ts,
                });
            }
        }

        // 3. Prune expired low-support nodes and cap graph size.
        let min_w = self.config.min_prune_weight.max(0.01);
        self.nodes.retain(|n| n.total_weight() >= min_w);
        if self.nodes.len() > self.config.max_nodes {
            self.nodes.sort_by(|a, b| {
                b.total_weight()
                    .partial_cmp(&a.total_weight())
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            self.nodes.truncate(self.config.max_nodes);
        }

        self.last_dream_ts = now_ts;
        self.total_dreams += 1;
        consolidated
    }

    /// Retrieve compressed, sign-equivariant memory context for live inference at `now_ts`.
    #[must_use]
    pub fn retrieve_context(
        &self,
        symbol: &str,
        session_bucket: u8,
        vol_bucket: u8,
        fingerprint: &[f32; FINGERPRINT_DIM],
        now_ts: i64,
    ) -> MemoryContext {
        let sym = normalize_symbol(symbol);
        let half_life_secs = (self.config.half_life_days.max(1.0)) * 86_400.0;
        let ln2 = std::f64::consts::LN_2;

        let mut buy_num = 0.0f64;
        let mut buy_den = 0.0f64;
        let mut sell_num = 0.0f64;
        let mut sell_den = 0.0f64;
        let mut slip_num = 0.0f64;
        let mut slip_den = 0.0f64;
        let mut contra_num = 0.0f64;

        for n in &self.nodes {
            if n.symbol != sym {
                continue;
            }
            let bucket_match = if n.session_bucket == session_bucket && n.vol_bucket == vol_bucket {
                1.0
            } else if n.vol_bucket == vol_bucket {
                0.45
            } else {
                continue;
            };
            let sim = cosine_sim(&n.centroid, fingerprint);
            // Hierarchical graph retrieval (Learner-1 style):
            // strong weight for matching fingerprint clusters, plus softer regime-level graph edge
            // so a broad regime shift is still caught even on novel 8D feature vectors.
            let sim_w = if sim > 0.25 { 0.25 + 0.75 * sim } else { 0.25 };
            let age = (now_ts - n.last_updated_ts).max(0) as f64;
            let recency = (-ln2 * age / half_life_secs).exp();
            let k = bucket_match * sim_w * recency;

            let lw = n.long_weight * k;
            let sw = n.short_weight * k;
            buy_num += lw * n.long_mean_r;
            buy_den += lw;
            sell_num += sw * n.short_mean_r;
            sell_den += sw;

            let tw = lw + sw;
            slip_num += tw * n.mean_slippage_r;
            slip_den += tw;
            contra_num += tw * n.contradiction_score;
        }

        if slip_den <= 1e-6 {
            return MemoryContext::default();
        }

        let avg_contra = contra_num / slip_den;
        let sat = self.config.trust_saturation_trades.max(1.0);
        let support_trust = (slip_den / (slip_den + sat)).clamp(0.0, 1.0);
        let stability = (1.0 / (1.0 + 0.5 * avg_contra)).clamp(0.15, 1.0);
        let regime_trust = (support_trust * stability).clamp(0.0, 1.0);

        MemoryContext {
            buy_bias_r: if buy_den > 1e-6 {
                (buy_num / buy_den).clamp(-1.5, 1.5)
            } else {
                0.0
            },
            sell_bias_r: if sell_den > 1e-6 {
                (sell_num / sell_den).clamp(-1.5, 1.5)
            } else {
                0.0
            },
            expected_slippage_r: (slip_num / slip_den).clamp(0.0, 3.0),
            regime_trust,
            effective_support: slip_den,
            regime_shift_detected: avg_contra >= 1.25,
        }
    }
}

/// Inner **Dory 2.0** iterative refinement loop conditioned on Learner-1 [`MemoryContext`].
///
/// Uses asymmetric risk-first (`veto_only`) modulation by default so memory never chases noisy
/// short-term winning streaks, while aggressively attenuating/vetoing losing regimes, high
/// realized slippage, and detected regime shifts.
///
/// Guarantees:
/// - Exact BUY/SELL sign equivariance:
///   `refine([p_sell, p_buy, p_wait], mem.mirror_sign()) == [out.probs[1], out.probs[0], out.probs[2]]`
/// - Valid probability simplex (`sum == 1.0`, every entry finite and `>= 0.0`).
#[must_use]
pub fn dory_learner_refine(
    base_probs: [f64; 3],
    mem: &MemoryContext,
    max_loops: usize,
) -> RefinedDecision {
    dory_learner_refine_mode(base_probs, mem, max_loops, true)
}

/// Configurable version of [`dory_learner_refine`] allowing bidirectional (`veto_only = false`)
/// or risk-first veto-only (`veto_only = true`) memory modulation.
#[must_use]
pub fn dory_learner_refine_mode(
    base_probs: [f64; 3],
    mem: &MemoryContext,
    max_loops: usize,
    veto_only: bool,
) -> RefinedDecision {
    let eps = 1e-6;
    let mut p = [
        base_probs[0].max(eps),
        base_probs[1].max(eps),
        base_probs[2].max(eps),
    ];
    let s0 = p[0] + p[1] + p[2];
    if !s0.is_finite() || s0 <= 0.0 {
        return RefinedDecision {
            probs: [0.0, 0.0, 1.0],
            loops_used: 1,
            memory_applied: false,
        };
    }
    p = [p[0] / s0, p[1] / s0, p[2] / s0];

    let k_max = max_loops.clamp(1, 8);
    if mem.regime_trust <= 1e-4 && !mem.regime_shift_detected {
        return RefinedDecision {
            probs: p,
            loops_used: 1,
            memory_applied: false,
        };
    }

    let buy_bias = if veto_only {
        mem.buy_bias_r.min(0.0)
    } else {
        mem.buy_bias_r
    };
    let sell_bias = if veto_only {
        mem.sell_bias_r.min(0.0)
    } else {
        mem.sell_bias_r
    };

    // Work in centered log-probability space with damped recurrent updates (Dory-style).
    let mut logits = [p[0].ln(), p[1].ln(), p[2].ln()];
    let trust = mem.regime_trust.clamp(0.0, 1.0);
    // When a regime shift is actively detected, do not damp the protective abstain response.
    let guard_trust = if mem.regime_shift_detected {
        trust.max(0.70)
    } else {
        trust
    };
    let slip_penalty = (mem.expected_slippage_r * 0.65).clamp(0.0, 1.5);
    let shift_penalty = if mem.regime_shift_detected { 0.55 } else { 0.0 };

    let mut loops_used = 0usize;
    let mut prev_p = p;

    for step in 0..k_max {
        loops_used = step + 1;
        // Damping shrinks step size across loops for provable convergence.
        let eta = 0.45 / (1.0 + 0.30 * step as f64);

        // Directional memory residual (net of expected slippage) — strictly symmetric!
        let d_buy = guard_trust * (buy_bias - slip_penalty);
        let d_sell = guard_trust * (sell_bias - slip_penalty);
        // Symmetric negative-edge guard: if either side's recent memory is negative, shift mass to WAIT.
        let neg_edge = (-buy_bias).max(0.0).max((-sell_bias).max(0.0));
        let d_wait = guard_trust * (slip_penalty + shift_penalty + 0.60 * neg_edge);

        logits[0] += eta * d_buy;
        logits[1] += eta * d_sell;
        logits[2] += eta * d_wait;

        let mx = logits[0].max(logits[1]).max(logits[2]);
        let e0 = (logits[0] - mx).exp();
        let e1 = (logits[1] - mx).exp();
        let e2 = (logits[2] - mx).exp();
        let es = e0 + e1 + e2;
        let cur_p = [e0 / es, e1 / es, e2 / es];

        let max_delta = (cur_p[0] - prev_p[0])
            .abs()
            .max((cur_p[1] - prev_p[1]).abs())
            .max((cur_p[2] - prev_p[2]).abs());
        prev_p = cur_p;

        // Early exit when latent loop stabilizes.
        if step >= 1 && max_delta < 2e-3 {
            break;
        }
    }

    RefinedDecision {
        probs: prev_p,
        loops_used,
        memory_applied: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fp(v: [f32; FINGERPRINT_DIM]) -> [f32; FINGERPRINT_DIM] {
        v
    }

    #[test]
    fn causal_ingestion_rejects_future_settlements() {
        let mut g = LearnerMemoryGraph::new(LearnerConfig::default());
        let future_ep = LearnerEpisode {
            symbol: "EURUSD".into(),
            session_bucket: 1,
            vol_bucket: 1,
            side: 1,
            realized_r: 1.5,
            slippage_r: 0.05,
            exit_ts: 2_000_000,
            fingerprint: fp([1.0, 0.5, 0.2, 0.0, 0.1, 0.3, -0.1, 0.2]),
        };
        assert!(!g.ingest_settled_trade(future_ep.clone(), 1_999_999));
        assert!(g.ingest_settled_trade(future_ep, 2_000_000));
        assert_eq!(g.episodes.len(), 1);
    }

    #[test]
    fn dreaming_consolidates_resolves_contradictions_and_prunes() {
        let mut g = LearnerMemoryGraph::new(LearnerConfig::default());
        let base_ts = 1_750_000_000i64;
        let f = fp([0.9, 0.4, 0.2, -0.1, 0.3, 0.1, 0.2, 0.0]);

        // Regime 1: longs win cleanly for 6 trades.
        for i in 0..6 {
            assert!(g.ingest_settled_trade(
                LearnerEpisode {
                    symbol: "XAUUSD".into(),
                    session_bucket: 2,
                    vol_bucket: 1,
                    side: 1,
                    realized_r: 1.2,
                    slippage_r: 0.04,
                    exit_ts: base_ts + i * 3600,
                    fingerprint: f,
                },
                base_ts + i * 3600,
            ));
        }
        assert_eq!(g.dream(base_ts + 6 * 3600), 6);
        assert_eq!(g.nodes.len(), 1);
        let ctx1 = g.retrieve_context("XAUUSD", 2, 1, &f, base_ts + 7 * 3600);
        assert!(
            ctx1.buy_bias_r > 0.9,
            "expected strong positive buy bias: {ctx1:?}"
        );
        assert!(!ctx1.regime_shift_detected);

        // Regime shift: 4 consecutive stop-outs in the same fingerprint invert the edge!
        for i in 0..4 {
            let ts = base_ts + (10 + i) * 3600;
            assert!(g.ingest_settled_trade(
                LearnerEpisode {
                    symbol: "XAUUSD".into(),
                    session_bucket: 2,
                    vol_bucket: 1,
                    side: 1,
                    realized_r: -1.0,
                    slippage_r: 0.12,
                    exit_ts: ts,
                    fingerprint: f,
                },
                ts,
            ));
        }
        g.dream(base_ts + 15 * 3600);
        let ctx2 = g.retrieve_context("XAUUSD", 2, 1, &f, base_ts + 16 * 3600);
        assert!(
            ctx2.buy_bias_r < ctx1.buy_bias_r,
            "contradiction must pull down stale optimism"
        );
        assert!(
            ctx2.regime_shift_detected,
            "expected regime shift flag after inversion: {ctx2:?}"
        );

        // Far future dream (1 year later) prunes expired node completely.
        g.dream(base_ts + 365 * 86_400);
        assert!(g.nodes.is_empty(), "stale nodes must be pruned cleanly");
    }

    #[test]
    fn dory_learner_loop_preserves_exact_sign_equivariance_and_abstains_on_bad_regime() {
        let base = [0.58, 0.22, 0.20];
        let mem = MemoryContext {
            buy_bias_r: 0.45,
            sell_bias_r: -0.30,
            expected_slippage_r: 0.05,
            regime_trust: 0.70,
            effective_support: 18.0,
            regime_shift_detected: false,
        };
        let r1 = dory_learner_refine(base, &mem, 4);
        let r2 = dory_learner_refine([base[1], base[0], base[2]], &mem.mirror_sign(), 4);
        assert!((r1.probs[0] - r2.probs[1]).abs() < 1e-12);
        assert!((r1.probs[1] - r2.probs[0]).abs() < 1e-12);
        assert!((r1.probs[2] - r2.probs[2]).abs() < 1e-12);
        assert!((r1.probs.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        // Veto-only mode suppresses losing SELL side without over-boosting BUY; bidirectional mode boosts BUY.
        assert!(
            r1.probs[1] < base[1],
            "negative sell memory must attenuate SELL"
        );
        let r_bi = dory_learner_refine_mode(base, &mem, 4, false);
        assert!(
            r_bi.probs[0] > base[0],
            "bidirectional positive memory bias should reinforce BUY"
        );

        // Adverse regime shift + high slippage pushes mass into WAIT.
        let bad_mem = MemoryContext {
            buy_bias_r: -0.60,
            sell_bias_r: -0.50,
            expected_slippage_r: 0.35,
            regime_trust: 0.80,
            effective_support: 20.0,
            regime_shift_detected: true,
        };
        let r_bad = dory_learner_refine(base, &bad_mem, 4);
        assert!(
            r_bad.probs[2] > base[2] + 0.25,
            "adverse regime must shift heavily to WAIT: {r_bad:?}"
        );
    }
}
