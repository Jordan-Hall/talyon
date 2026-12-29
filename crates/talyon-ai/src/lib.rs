//! `talyon-ai` — Standalone, zero-I/O, pure-Rust AI inference crate for Talyon.
//!
//! Compiles in seconds for native Desktop/Server, Android JNI, iOS C-FFI, and Browser WASM
//! (`wasm32-unknown-unknown`) with ONLY `serde` + `serde_json` dependencies:
//! - [`nexus_kernel`]: Dory 2.0 Gated DeltaProduct, DeepSeek Engram, ChebyKAN, Oblivious GBDT,
//!   Titans Online Surprise Memory, Rough-Path Depth-2 Lévy Area, and FracDiff (`d=0.40`).
//! - [`nexus_v10`]: Nexus v10 Wave 8 Edge (`58 -> PLR-Dory K=4`, `97.6K` params, `< 15 µs/bar`).
//! - [`nexus_v11`]: Nexus v11 Wave 9 XL EdgePro (`72 -> SwiGLU-Dory K=6` + QR-DQN CVaR/MFE, `703K` params, `< 90 µs/bar`).
//! - [`nexus_v9`]: Nexus v9.2 Standalone Edge (`16 -> 64 -> 64 -> 3` exact sign-equivariant SiLU student, `< 3 µs/bar`).
//! - [`nexus_fast`]: Zero-allocation cache-packed `f32` SIMD inference kernel (`~30 µs/bar` v6, `<10 µs/bar` Nano).
//! - [`nexus_exit`]: Post-entry dynamic AI exit policy & micro-account lot-step sizer.
//! - [`portfolio_risk`]: Quadratic correlated portfolio heat solver, inverse-vol targeting, & `LiveDriftGuard`.
//! - [`non_decision_ai`]: `MacroRegime` (FRED), `TiltGuard AI`, `Dynamic TailRisk`, `ExecCost`, & `NewsPulse`.
//! - [`learner_memory`]: Dory-Learner dual-loop continual regime memory graph & iterative refinement.
//! - [`falcon_fwa`]: Pure-Rust `O(1)`-per-bar Falcon-1/2/3 Fast Weight Attention (arXiv:2608.27763).
//! - [`trade_lm`]: `TradeLM` local Subword BPE + Per-Row INT8 + `O(T)` KV-cache Chat LLM (`~554 tok/s`).

use serde::{Deserialize, Serialize};

/// Minimal OHLCV bar trait so `talyon-ai` stays decoupled from broker/engine types.
pub trait OhlcvBar {
    fn bar_time(&self) -> i64;
    fn bar_open(&self) -> f64;
    fn bar_high(&self) -> f64;
    fn bar_low(&self) -> f64;
    fn bar_close(&self) -> f64;
    fn bar_volume(&self) -> f64;
}

/// Standalone OHLCV bar struct for callers using `talyon-ai` directly without `talyon-core`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct AiBar {
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

impl OhlcvBar for AiBar {
    #[inline]
    fn bar_time(&self) -> i64 {
        self.time
    }
    #[inline]
    fn bar_open(&self) -> f64 {
        self.open
    }
    #[inline]
    fn bar_high(&self) -> f64 {
        self.high
    }
    #[inline]
    fn bar_low(&self) -> f64 {
        self.low
    }
    #[inline]
    fn bar_close(&self) -> f64 {
        self.close
    }
    #[inline]
    fn bar_volume(&self) -> f64 {
        self.volume
    }
}

pub mod falcon_fwa;
pub mod learner_memory;
pub mod nexus_exit;
pub mod nexus_fast;
pub mod nexus_kernel;
pub mod nexus_v10;
pub mod nexus_v11;
pub mod nexus_v9;
pub mod non_decision_ai;
pub mod portfolio_risk;
pub mod risk_bands;
pub mod trade_lm;

#[cfg(not(target_arch = "wasm32"))]
pub fn candidate_models_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(env_dir) = std::env::var("TALYON_MODELS_DIR") {
        if !env_dir.trim().is_empty() {
            dirs.push(std::path::PathBuf::from(env_dir));
        }
    }
    let manifest_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(std::path::Path::to_path_buf);
    if let Some(root) = manifest_root {
        dirs.push(root.join("data").join("models"));
        dirs.push(root.join("web").join("public").join("models"));
    }
    dirs.push(std::path::PathBuf::from("data/models"));
    dirs.push(std::path::PathBuf::from("web/public/models"));
    dirs
}

#[cfg(not(target_arch = "wasm32"))]
pub fn resolve_models_dir() -> std::path::PathBuf {
    let candidates = candidate_models_dirs();
    for d in &candidates {
        if d.join("manifest.json").is_file() {
            return d.clone();
        }
    }
    for d in &candidates {
        if d.exists() {
            return d.clone();
        }
    }
    std::path::PathBuf::from("web/public/models")
}
