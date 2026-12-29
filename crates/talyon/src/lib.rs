//! # `talyon` — Multi-Asset Rust Trading SDK
//!
//! `talyon` unifies deterministic market analytics, charting studies, Pine Script
//! execution, orderflow microstructure, position sizing, risk guardrails, live
//! position management, multi-account trade copying, and broker wire protocols
//! (`broker-wire`) behind clean Cargo feature flags.
//!
//! Built for stocks, futures, FX, indices, commodities, and crypto — with zero
//! hardcoded strategies, zero bundled signal feeds, and deterministic pure-Rust
//! building blocks.
//!
//! ## Enabled Modules (by feature)
//!
//! - `pine` *(default)*: Pine Script v4/v5/v6 compiler, VM, 50+ TA indicators, and backtester ([`talyon-pine`](https://docs.rs/talyon-pine)).
//! - `script` *(default)*: TalyonScript non-repainting, orderflow-native TypeScript-syntax scripting language & VM ([`talyon-script`](https://docs.rs/talyon-script)).
//! - `studies` *(default)*: Chart studies, VPVR/FRVP, TPO profile, CVD, Renko/Range bars ([`talyon-studies`](https://docs.rs/talyon-studies)).
//! - `orderflow` *(default)*: Multi-venue orderbook, heatmap, footprint bars, delta, and detectors ([`talyon-orderflow`](https://docs.rs/talyon-orderflow)).
//! - `ai` *(default)*: Pure-Rust on-device trading AI (Nexus SIMD kernel, TradeLM INT8 BPE, AI dynamic exits, portfolio risk, and non-decision AI) ([`talyon-ai`](https://docs.rs/talyon-ai)).
//! - `sizing` *(default)*: Multi-asset position sizing, risk math, margin guard, split-entry/TP ladders ([`talyon-sizing`](https://docs.rs/talyon-sizing)).
//! - `propguard` *(default)*: Drawdown, consistency, and news-blackout risk guardrails ([`talyon-propguard`](https://docs.rs/talyon-propguard)).
//! - `alerts` *(default)*: Price, trendline/ray cross, zone touch, and indicator alerts ([`talyon-alerts`](https://docs.rs/talyon-alerts)).
//! - `orders` *(default)*: OCO brackets, pending-order guards, and atomic batch planners ([`talyon-orders`](https://docs.rs/talyon-orders)).
//! - `positions` *(default)*: Multi-stage partials, breakeven, 5-mode trailing stops, and safe reverse ([`talyon-positions`](https://docs.rs/talyon-positions)).
//! - `copier` *(default)*: Multi-account trade copier with per-follower risk scaling ([`talyon-copier`](https://docs.rs/talyon-copier)).
//! - `analytics` *(default)*: MAE/MFE excursion, session heatmaps, and zero-lookahead MTF replay ([`talyon-analytics`](https://docs.rs/talyon-analytics)).
//! - `scanner` *(default)*: Multi-symbol x multi-timeframe confluence screener ([`talyon-scanner`](https://docs.rs/talyon-scanner)).
//! - `exec-audit` *(default)*: Execution latency, signed slippage, and broker fill-quality scorecards ([`talyon-exec-audit`](https://docs.rs/talyon-exec-audit)).
//! - `wire` *(default)*: Companion multi-broker wire-protocol SDK ([`broker-wire`](https://docs.rs/broker-wire)).
//! - `core` *(optional)*: Full execution engine, ledger, signal-channel router, and HTTP/WS server ([`talyon-core`](https://docs.rs/talyon-core)).
//!
//! ## Quick Start
//!
//! ```rust
//! use talyon::SdkModule;
//!
//! let modules = talyon::enabled_modules();
//! assert!(modules.contains(&SdkModule::Pine));
//! assert!(modules.contains(&SdkModule::Sizing));
//! ```

#![forbid(unsafe_code)]
#![warn(missing_docs, missing_debug_implementations)]

#[cfg(feature = "pine")]
pub use talyon_pine as pine;

#[cfg(feature = "script")]
pub use talyon_script as script;

#[cfg(feature = "studies")]
pub use talyon_studies as studies;

#[cfg(feature = "orderflow")]
pub use talyon_orderflow as orderflow;

#[cfg(feature = "ai")]
pub use talyon_ai as ai;

#[cfg(feature = "sizing")]
pub use talyon_sizing as sizing;

#[cfg(feature = "propguard")]
pub use talyon_propguard as propguard;

#[cfg(feature = "alerts")]
pub use talyon_alerts as alerts;

#[cfg(feature = "orders")]
pub use talyon_orders as orders;

#[cfg(feature = "positions")]
pub use talyon_positions as positions;

#[cfg(feature = "copier")]
pub use talyon_copier as copier;

#[cfg(feature = "analytics")]
pub use talyon_analytics as analytics;

#[cfg(feature = "scanner")]
pub use talyon_scanner as scanner;

#[cfg(feature = "exec-audit")]
pub use talyon_exec_audit as exec_audit;

#[cfg(feature = "wire")]
pub use broker_wire as wire;

#[cfg(feature = "core")]
pub use talyon_core as core;

/// Trading SDK capabilities compiled into this `talyon` build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SdkModule {
    /// Pine Script compiler, VM, TA library, and backtester (`talyon-pine`).
    Pine,
    /// TalyonScript non-repainting orderflow scripting language & VM (`talyon-script`).
    Script,
    /// Technical studies, volume profiles, TPO, CVD, and Renko/Range bars (`talyon-studies`).
    Studies,
    /// Orderbook, heatmap, footprint, delta, and microstructure detectors (`talyon-orderflow`).
    Orderflow,
    /// Pure-Rust on-device trading AI (`talyon-ai`).
    Ai,
    /// Multi-asset position sizing and ticket preview math (`talyon-sizing`).
    Sizing,
    /// Account and prop-firm risk guardrails (`talyon-propguard`).
    PropGuard,
    /// Price, trendline, zone, and indicator alert engine (`talyon-alerts`).
    Alerts,
    /// OCO brackets, pending guards, and batch order planning (`talyon-orders`).
    Orders,
    /// Position lifecycle: partials, breakeven, trailing, safe reverse (`talyon-positions`).
    Positions,
    /// Multi-account trade copier (`talyon-copier`).
    Copier,
    /// MAE/MFE excursion, heatmaps, and zero-lookahead MTF replay (`talyon-analytics`).
    Analytics,
    /// Multi-symbol x multi-timeframe confluence scanner (`talyon-scanner`).
    Scanner,
    /// Execution speed, slippage, and broker fill-quality telemetry (`talyon-exec-audit`).
    ExecAudit,
    /// Multi-broker wire protocols (`broker-wire`).
    Wire,
    /// Full execution engine and HTTP/WS server (`talyon-core`).
    Core,
}

impl SdkModule {
    /// Short stable identifier for diagnostics and feature inspection.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pine => "pine",
            Self::Script => "script",
            Self::Studies => "studies",
            Self::Orderflow => "orderflow",
            Self::Ai => "ai",
            Self::Sizing => "sizing",
            Self::PropGuard => "propguard",
            Self::Alerts => "alerts",
            Self::Orders => "orders",
            Self::Positions => "positions",
            Self::Copier => "copier",
            Self::Analytics => "analytics",
            Self::Scanner => "scanner",
            Self::ExecAudit => "exec-audit",
            Self::Wire => "wire",
            Self::Core => "core",
        }
    }
}

impl std::fmt::Display for SdkModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Returns the list of SDK modules enabled via Cargo features in this build.
#[must_use]
pub fn enabled_modules() -> Vec<SdkModule> {
    let mut out = Vec::with_capacity(16);
    #[cfg(feature = "pine")]
    out.push(SdkModule::Pine);
    #[cfg(feature = "script")]
    out.push(SdkModule::Script);
    #[cfg(feature = "studies")]
    out.push(SdkModule::Studies);
    #[cfg(feature = "orderflow")]
    out.push(SdkModule::Orderflow);
    #[cfg(feature = "ai")]
    out.push(SdkModule::Ai);
    #[cfg(feature = "sizing")]
    out.push(SdkModule::Sizing);
    #[cfg(feature = "propguard")]
    out.push(SdkModule::PropGuard);
    #[cfg(feature = "alerts")]
    out.push(SdkModule::Alerts);
    #[cfg(feature = "orders")]
    out.push(SdkModule::Orders);
    #[cfg(feature = "positions")]
    out.push(SdkModule::Positions);
    #[cfg(feature = "copier")]
    out.push(SdkModule::Copier);
    #[cfg(feature = "analytics")]
    out.push(SdkModule::Analytics);
    #[cfg(feature = "scanner")]
    out.push(SdkModule::Scanner);
    #[cfg(feature = "exec-audit")]
    out.push(SdkModule::ExecAudit);
    #[cfg(feature = "wire")]
    out.push(SdkModule::Wire);
    #[cfg(feature = "core")]
    out.push(SdkModule::Core);
    out
}

/// Convenient glob re-exports (`use talyon::prelude::*;`).
pub mod prelude {
    pub use crate::{SdkModule, enabled_modules};
    #[cfg(feature = "wire")]
    pub use broker_wire::prelude as wire_prelude;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_features_expose_core_trading_modules() {
        let mods = enabled_modules();
        assert!(mods.contains(&SdkModule::Pine));
        assert!(mods.contains(&SdkModule::Studies));
        assert!(mods.contains(&SdkModule::Orderflow));
        assert!(mods.contains(&SdkModule::Sizing));
        assert!(mods.contains(&SdkModule::PropGuard));
        assert!(mods.contains(&SdkModule::Wire));
        assert_eq!(SdkModule::Orderflow.to_string(), "orderflow");
    }
}
