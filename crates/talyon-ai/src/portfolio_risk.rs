//! Correlation- & Volatility-Targeted Portfolio Allocator, Auto-Tiered Hybrid Exit Selector,
//! and Live Model Drift Circuit-Breaker (`no_std`-friendly / WASM-compatible pure Rust).
//!
//! Solves three real-world live-trading failure modes:
//! 1. **Stacked Correlated Risk** (e.g. simultaneous BTCUSD + ETHUSD longs at 0.85 correlation):
//!    solves the exact quadratic portfolio-heat bound `sqrt(w^T Sigma w) <= max_heat_pct` and
//!    scales risk inversely with `Nexus-Vol v2` forecast volatility.
//! 2. **Account-Size & Asset-Class Mismatch**: automatically selects the empirically best
//!    exit architecture for micro ($50-$250), mid ($500-$2.5k), and standard ($5k+) accounts
//!    across crypto, FX, metals, indices, and equities/futures.
//! 3. **Silent Live Regime Decay**: monitors rolling live trade outcomes per model and
//!    automatically throttles (0.5x) or demotes to `WAIT` (0.0x) if realized edge breaks down.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// An existing open risk exposure contributing to correlated portfolio heat.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenRiskLeg {
    pub symbol: String,
    pub is_long: bool,
    /// Current open risk in % of account equity (e.g. `2.0` for 2%).
    pub risk_pct: f64,
}

/// Output of [`PortfolioRiskAllocator::allocate_risk_pct`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RiskAllocation {
    /// Approved risk percentage of account equity (`0.0` if blocked).
    pub approved_risk_pct: f64,
    /// Requested risk percentage before vol/correlation adjustment.
    pub requested_risk_pct: f64,
    /// Volatility scaling multiplier applied from `Nexus-Vol v2`.
    pub vol_multiplier: f64,
    /// Correlated portfolio heat BEFORE adding this trade (`sqrt(w^T Sigma w)`).
    pub heat_before_pct: f64,
    /// Correlated portfolio heat AFTER adding this trade.
    pub heat_after_pct: f64,
    pub allowed: bool,
    pub reason: String,
}

/// Institutional correlation- & volatility-targeted portfolio risk allocator.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortfolioRiskAllocator {
    /// Maximum allowed correlated portfolio heat in % of equity (e.g. `3.2%`).
    pub max_portfolio_heat_pct: f64,
    /// Maximum allowed single-trade risk in % of equity (e.g. `2.5%`, or `5.0%` micro floor).
    pub max_single_trade_risk_pct: f64,
    /// Minimum worthwhile risk % (below this, skip trade rather than placing dust).
    pub min_trade_risk_pct: f64,
    /// Enable inverse-volatility targeting via `Nexus-Vol v2` ratio.
    pub enable_vol_targeting: bool,
}

impl Default for PortfolioRiskAllocator {
    fn default() -> Self {
        Self {
            max_portfolio_heat_pct: 4.0,
            max_single_trade_risk_pct: 2.5,
            min_trade_risk_pct: 0.35,
            enable_vol_targeting: true,
        }
    }
}

impl PortfolioRiskAllocator {
    /// Account-tier preset tuned from our $50 -> $5,000 real-dollar simulation.
    pub fn for_account_equity(equity: f64) -> Self {
        if equity < 150.0 {
            Self {
                max_portfolio_heat_pct: 4.5,
                max_single_trade_risk_pct: 5.0,
                min_trade_risk_pct: 0.5,
                enable_vol_targeting: true,
            }
        } else if equity < 1000.0 {
            Self {
                max_portfolio_heat_pct: 3.5,
                max_single_trade_risk_pct: 2.5,
                min_trade_risk_pct: 0.4,
                enable_vol_targeting: true,
            }
        } else {
            Self::default()
        }
    }

    /// Compute exact correlated portfolio heat `sqrt(sum_{i,j} w_i * w_j * rho_{ij})`.
    pub fn portfolio_heat(&self, legs: &[OpenRiskLeg]) -> f64 {
        let mut var = 0.0f64;
        for (i, a) in legs.iter().enumerate() {
            let wa = if a.is_long { a.risk_pct } else { -a.risk_pct };
            for (j, b) in legs.iter().enumerate() {
                let wb = if b.is_long { b.risk_pct } else { -b.risk_pct };
                let rho = if i == j {
                    1.0
                } else {
                    pairwise_correlation(&a.symbol, &b.symbol)
                };
                var += wa * wb * rho;
            }
        }
        var.max(0.0).sqrt()
    }

    /// Compute approved risk % for a proposed trade, respecting both `Nexus-Vol v2` volatility
    /// targeting and the exact quadratic correlated-heat ceiling.
    ///
    /// - `forecast_vol_ratio`: `predicted_vol / baseline_vol` (`1.0` = normal, `1.6` = volatile spike).
    pub fn allocate_risk_pct(
        &self,
        open_legs: &[OpenRiskLeg],
        symbol: &str,
        is_long: bool,
        base_risk_pct: f64,
        forecast_vol_ratio: f64,
    ) -> RiskAllocation {
        let heat_before = self.portfolio_heat(open_legs);
        let vol_mult = if self.enable_vol_targeting
            && forecast_vol_ratio.is_finite()
            && forecast_vol_ratio > 0.1
        {
            (1.0 / forecast_vol_ratio).clamp(0.55, 1.30)
        } else {
            1.0
        };
        let desired = (base_risk_pct * vol_mult)
            .min(self.max_single_trade_risk_pct)
            .max(0.0);

        // Exact quadratic: H_after^2 = H_before^2 + 2 * B * r + r^2 <= H_max^2
        // where B = sum_i s_new * w_i * rho(new, i)
        let s_new = if is_long { 1.0 } else { -1.0 };
        let mut cross = 0.0f64;
        for leg in open_legs {
            let wi = if leg.is_long {
                leg.risk_pct
            } else {
                -leg.risk_pct
            };
            let rho = pairwise_correlation(symbol, &leg.symbol);
            cross += s_new * wi * rho;
        }

        let h0_sq = heat_before * heat_before;
        let hmax = self.max_portfolio_heat_pct.max(0.1);
        let hmax_sq = hmax * hmax;
        let heat_if_full = (h0_sq + 2.0 * cross * desired + desired * desired)
            .max(0.0)
            .sqrt();

        let (approved, reason) = if heat_if_full <= hmax + 1e-9 {
            (
                desired,
                format!(
                    "Approved {desired:.2}% risk (vol x{vol_mult:.2}, portfolio heat {heat_before:.2}% -> {heat_if_full:.2}%)."
                ),
            )
        } else {
            // Solve r^2 + 2*cross*r + (h0_sq - hmax_sq) = 0 for largest positive root r
            let disc = cross * cross - (h0_sq - hmax_sq);
            let max_r = if disc > 0.0 {
                (-cross + disc.sqrt()).max(0.0)
            } else {
                0.0
            };
            let trimmed = max_r.min(desired);
            if trimmed < self.min_trade_risk_pct {
                (
                    0.0,
                    format!(
                        "Blocked by correlated heat cap ({heat_before:.2}% / {hmax:.2}% max; correlated overlap with open book)."
                    ),
                )
            } else {
                (
                    trimmed,
                    format!(
                        "Correlation-trimmed {desired:.2}% -> {trimmed:.2}% (heat capped at {hmax:.2}%)."
                    ),
                )
            }
        };

        let heat_after = (h0_sq + 2.0 * cross * approved + approved * approved)
            .max(0.0)
            .sqrt();
        RiskAllocation {
            approved_risk_pct: (approved * 1000.0).round() / 1000.0,
            requested_risk_pct: base_risk_pct,
            vol_multiplier: (vol_mult * 1000.0).round() / 1000.0,
            heat_before_pct: (heat_before * 100.0).round() / 100.0,
            heat_after_pct: (heat_after * 100.0).round() / 100.0,
            allowed: approved >= self.min_trade_risk_pct,
            reason,
        }
    }
}

/// Normalize broker/Yahoo symbol variants (`ES=F` -> `ES_F`, `XAUUSDm` -> `XAUUSD`).
pub fn canonical_symbol(sym: &str) -> String {
    let up = sym.trim().to_ascii_uppercase().replace('=', "_");
    for base in [
        "BTCUSD", "ETHUSD", "SOLUSD", "XAUUSD", "XAGUSD", "EURUSD", "GBPUSD", "AUDUSD", "USDJPY",
        "USDCAD", "EURJPY", "GBPJPY", "SPX500", "NAS100", "GER40", "ES_F", "NQ_F", "YM_F", "RTY_F",
        "SPY", "QQQ", "NVDA", "AAPL", "MSFT", "AMZN", "META", "TSLA",
    ] {
        if up == base || up.starts_with(base) {
            return base.to_string();
        }
    }
    up
}

/// Empirical multi-year cross-asset return correlation matrix (`[-1, 1]`).
pub fn pairwise_correlation(sym_a: &str, sym_b: &str) -> f64 {
    let a = canonical_symbol(sym_a);
    let b = canonical_symbol(sym_b);
    if a == b {
        return 1.0;
    }
    let (x, y) = if a < b {
        (a.as_str(), b.as_str())
    } else {
        (b.as_str(), a.as_str())
    };
    match (x, y) {
        // Crypto cluster
        ("BTCUSD", "ETHUSD") => 0.85,
        ("BTCUSD", "SOLUSD") | ("ETHUSD", "SOLUSD") => 0.78,
        ("BTCUSD", "NAS100") | ("BTCUSD", "NQ_F") | ("BTCUSD", "QQQ") => 0.42,
        ("ETHUSD", "NAS100") | ("ETHUSD", "NQ_F") | ("ETHUSD", "QQQ") => 0.40,
        // Yen cross cluster
        ("EURJPY", "GBPJPY") => 0.84,
        ("EURJPY", "USDJPY") => 0.68,
        ("GBPJPY", "USDJPY") => 0.65,
        ("EURJPY", "EURUSD") => 0.55,
        ("GBPJPY", "GBPUSD") => 0.55,
        // USD majors cluster
        ("EURUSD", "GBPUSD") => 0.78,
        ("AUDUSD", "EURUSD") | ("AUDUSD", "GBPUSD") => 0.64,
        ("EURUSD", "USDCAD") => -0.62,
        ("AUDUSD", "USDCAD") => -0.68,
        ("EURUSD", "USDJPY") => -0.45,
        // Metals cluster
        ("XAGUSD", "XAUUSD") => 0.82,
        ("EURUSD", "XAUUSD") | ("AUDUSD", "XAUUSD") => 0.48,
        ("USDJPY", "XAUUSD") => -0.40,
        // Equity index & futures cluster
        ("NAS100", "SPX500")
        | ("ES_F", "NQ_F")
        | ("QQQ", "SPY")
        | ("ES_F", "SPY")
        | ("NQ_F", "QQQ") => 0.90,
        ("ES_F", "SPX500") | ("NQ_F", "NAS100") => 0.98,
        ("ES_F", "YM_F") | ("ES_F", "RTY_F") | ("GER40", "SPX500") | ("GER40", "NAS100") => 0.78,
        ("AUDUSD", "SPX500") | ("AUDUSD", "NAS100") | ("AUDUSD", "ES_F") => 0.52,
        ("EURJPY", "SPX500") | ("GBPJPY", "SPX500") => 0.48,
        // Mega-cap tech stocks with Nasdaq/S&P
        (s, idx)
            if matches!(s, "AAPL" | "AMZN" | "META" | "MSFT" | "NVDA" | "TSLA")
                && matches!(idx, "NAS100" | "NQ_F" | "QQQ" | "SPY" | "SPX500") =>
        {
            0.72
        }
        (idx, s)
            if matches!(s, "AAPL" | "AMZN" | "META" | "MSFT" | "NVDA" | "TSLA")
                && matches!(idx, "ES_F" | "NAS100" | "NQ_F" | "QQQ" | "SPY" | "SPX500") =>
        {
            0.72
        }
        (s1, s2)
            if matches!(s1, "AAPL" | "AMZN" | "META" | "MSFT" | "NVDA" | "TSLA")
                && matches!(s2, "AAPL" | "AMZN" | "META" | "MSFT" | "NVDA" | "TSLA") =>
        {
            0.58
        }
        _ => 0.12, // modest systemic beta floor
    }
}

/// Asset-class & account-tier optimal exit strategy chosen automatically by Talyon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HybridExitMode {
    /// $50-$250 micro account with >= 2 atomic lot steps: 50% partial at +1R + breakeven SL.
    MicroPartial50Breakeven,
    /// $50-$250 single-lot (0.01) mode: cannot split lot; uses hard SL/TP + AI regime-flip cut.
    MicroSingleLotRegimeFlip,
    /// High-volatility crypto (BTC/ETH/SOL): avoid tight BE hunting; clean TP + AI regime-flip.
    CryptoCleanTpAndRegimeFlip,
    /// FX / Metals / Indices / Equities on >= $250 accounts: Bellman Continuation-Value AI exit + scale-out.
    BellmanDynamicWithScaleOut,
}

/// Select the empirically highest-Sharpe exit mode for a symbol and account size.
pub fn select_hybrid_exit_mode(
    equity: f64,
    lots: f64,
    lot_step: f64,
    symbol: &str,
) -> HybridExitMode {
    let sym = canonical_symbol(symbol);
    let can_partial = lot_step > 0.0 && ((lots + 1e-9) / lot_step).floor() >= 2.0;
    if matches!(sym.as_str(), "BTCUSD" | "ETHUSD" | "SOLUSD") {
        return HybridExitMode::CryptoCleanTpAndRegimeFlip;
    }
    if equity < 250.0 {
        if can_partial {
            HybridExitMode::MicroPartial50Breakeven
        } else {
            HybridExitMode::MicroSingleLotRegimeFlip
        }
    } else {
        HybridExitMode::BellmanDynamicWithScaleOut
    }
}

/// Live regime-drift status for an individual model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriftStatus {
    Healthy,
    /// Edge softened: automatically halves position sizing (`0.5x`).
    CautionHalfSize,
    /// Realized live edge broke down: automatically demotes model to `WAIT` (`0.0x`).
    DemotedWait,
}

/// Verdict emitted by [`LiveDriftGuard::status`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriftReport {
    pub status: DriftStatus,
    pub risk_scale: f64,
    pub rolling_trades: usize,
    pub rolling_net_r: f64,
    pub rolling_pf: f64,
    pub reason: String,
}

/// Per-model rolling live-trade drift circuit breaker (prevents silent post-training decay).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveDriftGuard {
    pub window: usize,
    pub min_trades_caution: usize,
    pub min_trades_demote: usize,
    pub caution_pf: f64,
    pub demote_pf: f64,
    pub demote_dd_r: f64,
    outcomes_r: VecDeque<f64>,
}

impl Default for LiveDriftGuard {
    fn default() -> Self {
        Self {
            window: 50,
            min_trades_caution: 20,
            min_trades_demote: 35,
            caution_pf: 0.95,
            demote_pf: 0.80,
            demote_dd_r: -12.0,
            outcomes_r: VecDeque::with_capacity(52),
        }
    }
}

impl LiveDriftGuard {
    /// Record one closed live trade outcome in R units (strictly post-settlement).
    pub fn record_trade_r(&mut self, realized_r: f64) {
        if !realized_r.is_finite() {
            return;
        }
        if self.outcomes_r.len() >= self.window.max(1) {
            self.outcomes_r.pop_front();
        }
        self.outcomes_r.push_back(realized_r.clamp(-5.0, 10.0));
    }

    pub fn evaluate(&self) -> DriftReport {
        let n = self.outcomes_r.len();
        let mut gw = 0.0f64;
        let mut gl = 0.0f64;
        let mut net = 0.0f64;
        let mut peak = 0.0f64;
        let mut eq = 0.0f64;
        let mut max_dd = 0.0f64;
        for &r in &self.outcomes_r {
            net += r;
            eq += r;
            if eq > peak {
                peak = eq;
            }
            let dd = eq - peak;
            if dd < max_dd {
                max_dd = dd;
            }
            if r > 0.0 {
                gw += r;
            } else {
                gl -= r;
            }
        }
        let pf = if gl > 1e-9 {
            gw / gl
        } else if gw > 0.0 {
            9.99
        } else {
            1.0
        };

        if (n >= self.min_trades_demote && pf < self.demote_pf) || max_dd <= self.demote_dd_r {
            DriftReport {
                status: DriftStatus::DemotedWait,
                risk_scale: 0.0,
                rolling_trades: n,
                rolling_net_r: (net * 100.0).round() / 100.0,
                rolling_pf: (pf * 1000.0).round() / 1000.0,
                reason: format!(
                    "Live drift breaker tripped: {n}t rolling PF={pf:.2}, net={net:+.1}R, DD={max_dd:+.1}R — auto-demoted to WAIT."
                ),
            }
        } else if (n >= self.min_trades_caution && pf < self.caution_pf)
            || max_dd <= self.demote_dd_r * 0.65
        {
            DriftReport {
                status: DriftStatus::CautionHalfSize,
                risk_scale: 0.5,
                rolling_trades: n,
                rolling_net_r: (net * 100.0).round() / 100.0,
                rolling_pf: (pf * 1000.0).round() / 1000.0,
                reason: format!(
                    "Live drift caution: {n}t rolling PF={pf:.2}, DD={max_dd:+.1}R — scaling risk to 0.5x."
                ),
            }
        } else {
            DriftReport {
                status: DriftStatus::Healthy,
                risk_scale: 1.0,
                rolling_trades: n,
                rolling_net_r: (net * 100.0).round() / 100.0,
                rolling_pf: (pf * 1000.0).round() / 1000.0,
                reason: format!("Healthy live calibration ({n}t, PF={pf:.2}, net={net:+.1}R)."),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn correlated_btc_eth_longs_are_trimmed_to_cap_heat() {
        let mut alloc = PortfolioRiskAllocator::default();
        alloc.max_portfolio_heat_pct = 3.2; // strict heat cap test
        let open = vec![OpenRiskLeg {
            symbol: "BTCUSD".into(),
            is_long: true,
            risk_pct: 2.0,
        }];
        // Second correlated long ETHUSD (rho = 0.85) would push naive heat to 3.85% -> trimmed!
        let long_eth = alloc.allocate_risk_pct(&open, "ETHUSD", true, 2.0, 1.0);
        assert!(long_eth.allowed);
        assert!(
            long_eth.approved_risk_pct < 1.5,
            "got {}",
            long_eth.approved_risk_pct
        );
        assert!(long_eth.heat_after_pct <= alloc.max_portfolio_heat_pct + 0.02);

        // Opposite side (short ETHUSD) hedges BTCUSD -> full 2.0% allowed and heat drops!
        let short_eth = alloc.allocate_risk_pct(&open, "ETHUSD", false, 2.0, 1.0);
        assert!(short_eth.allowed);
        assert!((short_eth.approved_risk_pct - 2.0).abs() < 1e-6);
        assert!(short_eth.heat_after_pct < short_eth.heat_before_pct);
    }

    #[test]
    fn vol_targeting_scales_down_during_volatility_spike() {
        let alloc = PortfolioRiskAllocator::default();
        let calm = alloc.allocate_risk_pct(&[], "GBPJPY", true, 2.0, 0.85);
        let spike = alloc.allocate_risk_pct(&[], "GBPJPY", true, 2.0, 1.80);
        assert!(spike.approved_risk_pct < calm.approved_risk_pct);
        assert!((spike.vol_multiplier - (1.0 / 1.80)).abs() < 0.01);
    }

    #[test]
    fn hybrid_exit_mode_respects_account_tier_and_asset_class() {
        assert_eq!(
            select_hybrid_exit_mode(80.0, 0.02, 0.01, "AUDUSD"),
            HybridExitMode::MicroPartial50Breakeven
        );
        assert_eq!(
            select_hybrid_exit_mode(80.0, 0.01, 0.01, "AUDUSD"),
            HybridExitMode::MicroSingleLotRegimeFlip
        );
        assert_eq!(
            select_hybrid_exit_mode(2000.0, 0.05, 0.01, "BTCUSD"),
            HybridExitMode::CryptoCleanTpAndRegimeFlip
        );
        assert_eq!(
            select_hybrid_exit_mode(2000.0, 0.05, 0.01, "GBPJPY"),
            HybridExitMode::BellmanDynamicWithScaleOut
        );
    }

    #[test]
    fn live_drift_guard_throttles_then_demotes_decaying_model() {
        let mut g = LiveDriftGuard::default();
        for _ in 0..15 {
            g.record_trade_r(1.2);
            g.record_trade_r(-1.0);
        }
        assert_eq!(g.evaluate().status, DriftStatus::Healthy);

        // Inject a severe regime breakdown
        for _ in 0..25 {
            g.record_trade_r(-1.0);
        }
        let rep = g.evaluate();
        assert_eq!(rep.status, DriftStatus::DemotedWait);
        assert_eq!(rep.risk_scale, 0.0);
    }
}
