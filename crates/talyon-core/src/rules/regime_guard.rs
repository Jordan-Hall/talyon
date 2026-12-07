//! Auto-Pause Regime Guard for live automated strategies.
//!
//! Tracks recent closed strategy deals and protects the account when market
//! conditions shift against a strategy:
//! - Steps a strategy down from `Auto` → `Alert` when it hits `max_consecutive_losses`
//!   straight losses OR exceeds `max_drawdown_r` rolling net R loss.
//! - Reports a clean `RegimeHealth` status (`healthy` / `caution` / `paused`) so
//!   Android, Web, and Native Desktop all display identical strategy health pills.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegimeHealth {
    /// `"healthy"`, `"caution"`, or `"paused"`.
    pub status: String,
    pub consecutive_losses: u32,
    pub rolling_r: f64,
    pub recent_trades: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Default for RegimeHealth {
    fn default() -> Self {
        Self {
            status: "healthy".into(),
            consecutive_losses: 0,
            rolling_r: 0.0,
            recent_trades: 0,
            reason: None,
        }
    }
}

/// Evaluate recent closed strategy outcomes (ordered oldest → newest) in R
/// multiples or cash (when `unit_risk_cash > 0.0`, converts net cash to R).
pub fn evaluate(
    recent_pnls: &[f64],
    unit_risk_cash: f64,
    max_consecutive_losses: u32,
    max_drawdown_r: f64,
) -> RegimeHealth {
    let window: Vec<f64> = recent_pnls.iter().rev().take(20).copied().collect();
    if window.is_empty() {
        return RegimeHealth::default();
    }

    let mut consecutive_losses: u32 = 0;
    for &p in &window {
        if p < -1e-9 {
            consecutive_losses += 1;
        } else if p > 1e-9 {
            break;
        }
    }

    let divisor = if unit_risk_cash > 1e-6 {
        unit_risk_cash
    } else {
        1.0
    };
    let r_series: Vec<f64> = window.iter().rev().map(|p| p / divisor).collect();
    let mut equity = 0.0_f64;
    let mut peak = 0.0_f64;
    let mut current_dd = 0.0_f64;
    for r in &r_series {
        equity += *r;
        if equity > peak {
            peak = equity;
        }
        current_dd = (peak - equity).max(0.0);
    }
    let rolling_r = (equity * 100.0).round() / 100.0;
    let dd_rounded = (current_dd * 100.0).round() / 100.0;

    let loss_breached = max_consecutive_losses > 0 && consecutive_losses >= max_consecutive_losses;
    let dd_breached = max_drawdown_r > 0.0 && current_dd >= max_drawdown_r;

    if loss_breached || dd_breached {
        let reason = if loss_breached && dd_breached {
            format!(
                "Auto-paused after {consecutive_losses} straight losses ({dd_rounded:.1}R drawdown). Switched to Alert until conditions improve."
            )
        } else if loss_breached {
            format!(
                "Auto-paused after {consecutive_losses} straight losses. Switched to Alert until conditions improve."
            )
        } else {
            format!(
                "Auto-paused at {dd_rounded:.1}R rolling drawdown (limit {max_drawdown_r:.1}R). Switched to Alert."
            )
        };
        return RegimeHealth {
            status: "paused".into(),
            consecutive_losses,
            rolling_r,
            recent_trades: window.len(),
            reason: Some(reason),
        };
    }

    let near_loss = max_consecutive_losses >= 2 && consecutive_losses + 1 >= max_consecutive_losses;
    let near_dd = max_drawdown_r > 0.0 && current_dd >= max_drawdown_r * 0.7;
    if near_loss || near_dd {
        let reason = if near_loss {
            format!("{consecutive_losses} straight losses — 1 away from auto-pause.")
        } else {
            format!("{dd_rounded:.1}R drawdown — nearing {max_drawdown_r:.1}R auto-pause guard.")
        };
        return RegimeHealth {
            status: "caution".into(),
            consecutive_losses,
            rolling_r,
            recent_trades: window.len(),
            reason: Some(reason),
        };
    }

    RegimeHealth {
        status: "healthy".into(),
        consecutive_losses,
        rolling_r,
        recent_trades: window.len(),
        reason: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_after_consecutive_loss_limit() {
        let h = evaluate(&[100.0, -50.0, -50.0, -50.0, -50.0], 50.0, 4, 5.0);
        assert_eq!(h.status, "paused");
        assert_eq!(h.consecutive_losses, 4);
        assert!(h.reason.as_deref().unwrap().contains("4 straight losses"));
    }

    #[test]
    fn pauses_on_rolling_drawdown_limit() {
        let h = evaluate(&[150.0, -100.0, -80.0], 50.0, 5, 3.0);
        assert_eq!(h.status, "paused");
        assert!(h.reason.as_deref().unwrap().contains("rolling drawdown"));
    }

    #[test]
    fn caution_when_one_loss_from_pause() {
        let h = evaluate(&[100.0, -50.0, -50.0, -50.0], 50.0, 4, 5.0);
        assert_eq!(h.status, "caution");
        assert_eq!(h.consecutive_losses, 3);
    }

    #[test]
    fn healthy_when_winning() {
        let h = evaluate(&[-50.0, 120.0, 90.0], 50.0, 4, 3.0);
        assert_eq!(h.status, "healthy");
        assert_eq!(h.consecutive_losses, 0);
        assert!(h.rolling_r > 0.0);
    }
}
