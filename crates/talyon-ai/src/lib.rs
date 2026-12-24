//! `talyon-ai` — Standalone, zero-I/O, pure-Rust AI inference crate for Talyon.
//!
//! Compiles in seconds for native Desktop/Server, Android JNI, iOS C-FFI, and Browser WASM
//! (`wasm32-unknown-unknown`) with ONLY `serde` + `serde_json` dependencies:
//! - [`nexus_kernel`]: Dory 2.0 Gated DeltaProduct, DeepSeek Engram, ChebyKAN, Oblivious GBDT,
//!   Titans Online Surprise Memory, Rough-Path Depth-2 Lévy Area, and FracDiff (`d=0.40`).
//! - [`nexus_fast`]: Zero-allocation cache-packed `f32` SIMD inference kernel (`~30 µs/bar` v6, `<10 µs/bar` Nano).
//! - [`nexus_exit`]: Post-entry dynamic AI exit policy & micro-account lot-step sizer.
//! - [`portfolio_risk`]: Quadratic correlated portfolio heat solver, inverse-vol targeting, & `LiveDriftGuard`.
//! - [`non_decision_ai`]: `MacroRegime` (FRED), `TiltGuard AI`, `Dynamic TailRisk`, `ExecCost`, & `NewsPulse`.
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

pub mod nexus_exit;
pub mod nexus_fast;
pub mod nexus_kernel;
pub mod non_decision_ai;
pub mod portfolio_risk;
pub mod trade_lm;
