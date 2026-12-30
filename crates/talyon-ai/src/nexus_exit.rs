//! Talyon Nexus AI Dynamic Trade-Management & Optimal-Stopping Exit Manager.
//!
//! Instead of placing a static TP/SL and going blind while the market shifts,
//! [`NexusExitPolicy`] re-evaluates an open position on every newly closed bar
//! (or live L2 microstructure update) using:
//!
//! 1. **Live Nexus v5 Probabilities & Volatility** (`[p_buy, p_sell, p_flat], pred_vol`):
//!    Detects regime flips, thesis decay, and volatility collapse in real time.
//! 2. **Learned Bellman Continuation-Value Network** (`V_cont(s_t) = E[R_hold - R_now | s_t]`):
//!    Ultra-compact pure-Rust neural head (`12 -> 16 -> 1`, Squared-ReLU, `< 1 µs`) trained
//!    strictly causally on historical open-trade trajectories to estimate whether holding
//!    from this bar has positive or negative expected incremental R.
//! 3. **Monotonic Risk Safety (Discipline-First)**:
//!    Hard broker SL is NEVER removed or widened. Dynamic actions can only exit early
//!    (`ExitNow` / `TakeProfitNow`), tighten SL monotonically (`TightenStop`), or
//!    ratchet SL + extend TP into a runner (`ExtendRunner`) when AI conviction stays high.
//!
//! Works 100% with standard broker candles (zero CME/COMEX required), and optionally fuses
//! free multi-venue crypto L2 toxicity/lean from `talyon-orderflow` when available.

use crate::nexus_kernel::NexusOutput;
use serde::{Deserialize, Serialize};

/// Number of state features fed to the Bellman Continuation-Value Exit Network.
pub const EXIT_STATE_FEATURES: usize = 12;

/// Current state of an open trade evaluated by [`NexusExitPolicy::evaluate`].
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct OpenPositionState {
    pub is_long: bool,
    pub entry_price: f64,
    pub current_price: f64,
    pub stop_loss: f64,
    pub take_profit: f64,
    /// Original 1R risk distance (`|entry_price - initial_sl|`).
    pub initial_risk: f64,
    /// Current rolling volatility scale (e.g. 20-bar range or ATR).
    pub bar_scale: f64,
    /// Bars elapsed since entry (`>= 1`).
    pub bars_held: usize,
    /// Planned maximum trade horizon in bars.
    pub max_horizon_bars: usize,
    /// Maximum Favorable Excursion in R seen so far (`>= 0.0`).
    pub max_favorable_r: f64,
    /// Maximum Adverse Excursion in R seen so far (`<= 0.0`).
    pub max_adverse_r: f64,
    /// Directional probability `p_our` recorded when the trade was opened.
    pub entry_prob: f64,
    /// Current bid-ask spread in price units.
    #[serde(default)]
    pub current_spread: f64,
    /// Optional L2 adverse-selection toxicity in `[0, 1]` from `talyon-orderflow`.
    #[serde(default)]
    pub l2_toxicity: f64,
    /// Optional L2 directional lean (`p_up - p_down`) in `[-1, +1]` from `talyon-orderflow`.
    #[serde(default)]
    pub l2_lean: f64,
    /// Current open lot size (optional; used to check if partial close is executable on micro accounts).
    #[serde(default)]
    pub lots: f64,
    /// Broker minimum lot step (default `0.01`; partials require `lots >= 2.0 * lot_step`).
    #[serde(default = "default_lot_step")]
    pub lot_step: f64,
    /// Whether TP1 partial has already been taken on this trade.
    #[serde(default)]
    pub partial_taken: bool,
}

fn default_lot_step() -> f64 {
    0.01
}

/// Micro-account safe lot-sizing verdict (supports $50 to $5,000+ accounts honestly).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MicroAccountSizePlan {
    pub lots: f64,
    pub effective_risk_pct: f64,
    pub can_take_partials: bool,
    pub max_partial_legs: usize,
    pub allowed: bool,
    pub note: String,
}

/// Compute broker-quantized lot size with strict micro-account ruin protection.
///
/// If even `min_lot` exceeds `max_risk_cap_pct` of equity (common on $50-$250 accounts on
/// high-dollar-value symbols like BTC/XAU/NAS100), returns `allowed = false` (`lots = 0.0`).
pub fn size_for_account(
    equity: f64,
    target_risk_pct: f64,
    stop_dollars_per_lot: f64,
    min_lot: f64,
    lot_step: f64,
    max_risk_cap_pct: f64,
) -> MicroAccountSizePlan {
    if !(equity > 0.0
        && target_risk_pct > 0.0
        && stop_dollars_per_lot > 0.0
        && min_lot > 0.0
        && lot_step > 0.0)
    {
        return MicroAccountSizePlan {
            lots: 0.0,
            effective_risk_pct: 0.0,
            can_take_partials: false,
            max_partial_legs: 0,
            allowed: false,
            note: "Invalid sizing inputs.".into(),
        };
    }
    let risk_budget = equity * (target_risk_pct / 100.0);
    let raw_lots = risk_budget / stop_dollars_per_lot;
    let stepped = (raw_lots / lot_step).floor() * lot_step;
    let lots = if stepped >= min_lot {
        stepped
    } else {
        // Check whether min_lot still stays within hard micro-account risk cap
        let min_risk_pct = (min_lot * stop_dollars_per_lot / equity) * 100.0;
        if min_risk_pct <= max_risk_cap_pct {
            min_lot
        } else {
            return MicroAccountSizePlan {
                lots: 0.0,
                effective_risk_pct: (min_risk_pct * 100.0).round() / 100.0,
                can_take_partials: false,
                max_partial_legs: 0,
                allowed: false,
                note: format!(
                    "Min lot {min_lot} risks {min_risk_pct:.1}% of ${equity:.0} (exceeds {max_risk_cap_pct:.1}% safety cap) — skip or use micro contract."
                ),
            };
        }
    };
    let eff_risk_pct = (lots * stop_dollars_per_lot / equity) * 100.0;
    let legs = ((lots + 1e-9) / lot_step).floor() as usize;
    let can_partial = legs >= 2;
    let note = if can_partial {
        format!(
            "{lots:.2} lots ({eff_risk_pct:.2}% risk) — partials enabled ({legs} atomic steps)."
        )
    } else {
        format!(
            "{lots:.2} lots ({eff_risk_pct:.2}% risk) — single-lot micro mode (partials unlock at {:.2} lots).",
            2.0 * lot_step
        )
    };
    MicroAccountSizePlan {
        lots: (lots * 10_000.0).round() / 10_000.0,
        effective_risk_pct: (eff_risk_pct * 100.0).round() / 100.0,
        can_take_partials: can_partial,
        max_partial_legs: legs,
        allowed: true,
        note,
    }
}

impl OpenPositionState {
    /// Current net unrealized return in units of `initial_risk` (after current spread).
    pub fn unrealized_r(&self) -> f64 {
        let risk = self.initial_risk.max(1e-9);
        let raw = if self.is_long {
            self.current_price - self.entry_price
        } else {
            self.entry_price - self.current_price
        };
        (raw - self.current_spread.max(0.0)) / risk
    }
}

/// Concrete trade-management instruction returned by the AI exit manager.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ExitAction {
    /// Keep existing hard SL and TP unchanged.
    Hold,
    /// Market-exit immediately to cut risk (AI regime flip or negative continuation value).
    ExitNow,
    /// Market-exit immediately to bank unrealized profit before momentum fades or reverses.
    TakeProfitNow,
    /// Tighten hard SL monotonically (Breakeven or volatility trail); TP unchanged.
    TightenStop { new_sl: f64 },
    /// Bank partial profit (`close_frac` in `(0, 1)`) and ratchet SL to breakeven/trail
    /// (only emitted when account lot size `>= 2 * lot_step`).
    PartialTakeProfit { close_frac: f64, new_sl: f64 },
    /// AI still strongly favors trend: lock profit with tighter SL and extend TP runner.
    ExtendRunner { new_sl: f64, new_tp: f64 },
}

/// Complete audit-ready decision emitted on every bar for an open trade.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExitDecision {
    pub action: ExitAction,
    /// Estimated expected incremental R from continuing to hold (`E[R_hold - R_now]`).
    pub continuation_r: f64,
    /// Current unrealized return in R.
    pub unrealized_r: f64,
    /// Live AI probability in our trade direction (`p_our`).
    pub p_our: f64,
    /// Live AI probability in the opposite direction (`p_opp`).
    pub p_opp: f64,
    /// Plain-English explanation for the trader UI & execution audit log.
    pub reason: String,
}

/// Compact pure-Rust Bellman Continuation-Value MLP (`12 -> H -> 1`, Squared-ReLU).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContinuationValueNet {
    pub feat_dim: usize,
    pub hidden_dim: usize,
    pub mean: Vec<f64>,
    pub std: Vec<f64>,
    pub w1: Vec<f64>,
    pub b1: Vec<f64>,
    pub w2: Vec<f64>,
    pub b2: f64,
    /// Optional linear skip (`feat_dim`).
    #[serde(default)]
    pub w_skip: Vec<f64>,
}

impl ContinuationValueNet {
    pub fn is_valid(&self) -> bool {
        let f = self.feat_dim;
        let h = self.hidden_dim;
        f == EXIT_STATE_FEATURES
            && h > 0
            && self.mean.len() == f
            && self.std.len() == f
            && self.w1.len() == h * f
            && self.b1.len() == h
            && self.w2.len() == h
            && (self.w_skip.is_empty() || self.w_skip.len() == f)
    }

    /// Predict `E[R_hold - R_now | state]` in R units.
    pub fn predict(&self, raw_state: &[f64; EXIT_STATE_FEATURES]) -> f64 {
        if !self.is_valid() {
            return 0.0;
        }
        let f = self.feat_dim;
        let h = self.hidden_dim;
        let mut x = [0.0; EXIT_STATE_FEATURES];
        for j in 0..f {
            x[j] = ((raw_state[j] - self.mean[j]) / self.std[j].max(1e-3)).clamp(-6.0, 6.0);
        }
        let mut out = self.b2;
        for i in 0..h {
            let mut s = self.b1[i];
            let row = i * f;
            for j in 0..f {
                s += self.w1[row + j] * x[j];
            }
            let r = s.max(0.0);
            out += self.w2[i] * (r * r);
        }
        if self.w_skip.len() == f {
            for j in 0..f {
                out += self.w_skip[j] * x[j];
            }
        }
        out.clamp(-3.0, 3.0)
    }
}

/// Complete serializable AI Dynamic Exit Policy (embeddable inside `PerMarketModel` / `TradeModel`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexusExitPolicy {
    /// Minimum bars held before AI early-exit can fire (prevents 1-bar entry noise).
    #[serde(default = "default_min_bars")]
    pub min_bars_before_exit: usize,
    /// Regime-flip exit: fire `ExitNow` if `p_opp >= flip_prob && p_opp - p_our >= flip_gap`.
    #[serde(default = "default_flip_prob")]
    pub flip_prob: f64,
    #[serde(default = "default_flip_gap")]
    pub flip_gap: f64,
    /// Learned continuation-value cut threshold when trade is losing (`continuation_r < cut_val_thresh`).
    #[serde(default = "default_cut_val")]
    pub cut_val_thresh: f64,
    /// Learned continuation-value take-profit threshold when `unrealized_r >= min_lock_r`.
    #[serde(default = "default_profit_val")]
    pub profit_val_thresh: f64,
    #[serde(default = "default_min_lock_r")]
    pub min_lock_r: f64,
    /// Breakeven shield: tighten SL to `entry + 0.05R` once `unrealized_r >= be_trigger_r`.
    #[serde(default = "default_be_trigger")]
    pub be_trigger_r: f64,
    /// Trailing stop activation (`unrealized_r >= trail_start_r`) and distance (`trail_dist_r` in R).
    #[serde(default = "default_trail_start")]
    pub trail_start_r: f64,
    #[serde(default = "default_trail_dist")]
    pub trail_dist_r: f64,
    /// Runner extension: when `unrealized_r >= runner_trigger_r` AND `p_our >= runner_prob`,
    /// ratchet SL and extend TP to `entry +/- runner_tp_r * risk`.
    #[serde(default = "default_runner_trigger")]
    pub runner_trigger_r: f64,
    #[serde(default = "default_runner_prob")]
    pub runner_prob: f64,
    #[serde(default = "default_runner_tp_r")]
    pub runner_tp_r: f64,
    /// Optional L2 adverse toxicity threshold for locking profits when orderflow turns against us.
    #[serde(default = "default_l2_tox")]
    pub l2_toxic_lock_thresh: f64,
    /// Optional partial-profit trigger in R (default `0.0` = disabled; e.g. `1.0` closes `partial_close_frac` at +1R when `lots >= 2*lot_step`).
    #[serde(default)]
    pub partial_trigger_r: f64,
    #[serde(default = "default_partial_frac")]
    pub partial_close_frac: f64,
    /// Optional trained Bellman Continuation-Value MLP (if `None`, uses analytical Bayesian estimate).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_net: Option<ContinuationValueNet>,
}

fn default_partial_frac() -> f64 {
    0.5
}

fn default_min_bars() -> usize {
    2
}
fn default_flip_prob() -> f64 {
    0.46
}
fn default_flip_gap() -> f64 {
    0.10
}
fn default_cut_val() -> f64 {
    -0.18
}
fn default_profit_val() -> f64 {
    -0.12
}
fn default_min_lock_r() -> f64 {
    0.45
}
fn default_be_trigger() -> f64 {
    0.85
}
fn default_trail_start() -> f64 {
    1.10
}
fn default_trail_dist() -> f64 {
    0.65
}
fn default_runner_trigger() -> f64 {
    1.20
}
fn default_runner_prob() -> f64 {
    0.48
}
fn default_runner_tp_r() -> f64 {
    3.0
}
fn default_l2_tox() -> f64 {
    0.65
}

impl Default for NexusExitPolicy {
    fn default() -> Self {
        Self {
            min_bars_before_exit: default_min_bars(),
            flip_prob: default_flip_prob(),
            flip_gap: default_flip_gap(),
            cut_val_thresh: default_cut_val(),
            profit_val_thresh: default_profit_val(),
            min_lock_r: default_min_lock_r(),
            be_trigger_r: default_be_trigger(),
            trail_start_r: default_trail_start(),
            trail_dist_r: default_trail_dist(),
            runner_trigger_r: default_runner_trigger(),
            runner_prob: default_runner_prob(),
            runner_tp_r: default_runner_tp_r(),
            l2_toxic_lock_thresh: default_l2_tox(),
            partial_trigger_r: 0.0,
            partial_close_frac: default_partial_frac(),
            value_net: None,
        }
    }
}

impl NexusExitPolicy {
    /// Build the 12-feature canonical state vector fed to `ContinuationValueNet`.
    pub fn build_state_features(
        pos: &OpenPositionState,
        ai: &NexusOutput,
    ) -> [f64; EXIT_STATE_FEATURES] {
        let (p_our, p_opp) = if pos.is_long {
            (ai.probs[0], ai.probs[1])
        } else {
            (ai.probs[1], ai.probs[0])
        };
        let p_flat = ai.probs[2];
        let delta_p = p_our - pos.entry_prob;
        let ur = pos.unrealized_r().clamp(-2.0, 6.0);
        let peak_r = pos.max_favorable_r.max(ur).clamp(0.0, 6.0);
        let dd_peak = (peak_r - ur).clamp(0.0, 6.0);
        let held_frac = (pos.bars_held as f64 / pos.max_horizon_bars.max(1) as f64).clamp(0.0, 2.0);
        let risk = pos.initial_risk.max(1e-9);
        let spread_r = (pos.current_spread.max(0.0) / risk).clamp(0.0, 1.0);
        let l2_lean_in_dir = if pos.is_long {
            pos.l2_lean
        } else {
            -pos.l2_lean
        };
        [
            p_our,
            p_opp,
            p_flat,
            delta_p,
            ai.pred_vol.clamp(0.0, 6.0),
            ur,
            peak_r,
            dd_peak,
            held_frac,
            spread_r,
            pos.l2_toxicity.clamp(0.0, 1.0),
            l2_lean_in_dir.clamp(-1.0, 1.0),
        ]
    }

    /// Evaluate the open position on the latest bar / tick and emit an auditable [`ExitDecision`].
    pub fn evaluate(&self, pos: &OpenPositionState, ai: &NexusOutput) -> ExitDecision {
        let (p_our, p_opp) = if pos.is_long {
            (ai.probs[0], ai.probs[1])
        } else {
            (ai.probs[1], ai.probs[0])
        };
        let ur = pos.unrealized_r();
        let state = Self::build_state_features(pos, ai);

        // Continuation value: learned Bellman MLP when present, else calibrated analytical edge proxy
        let cont_r = if let Some(net) = self.value_net.as_ref().filter(|n| n.is_valid()) {
            net.predict(&state)
        } else {
            // Analytical proxy: remaining upside weighted by p_our minus downside weighted by p_opp
            let risk = pos.initial_risk.max(1e-9);
            let tp_r = ((pos.take_profit - pos.entry_price).abs() / risk).max(1.0);
            let rem_up = (tp_r - ur).max(0.25);
            let rem_dn = (1.0 + ur).max(0.25);
            p_our * rem_up - p_opp * rem_dn
        };

        let l2_against = if pos.is_long {
            pos.l2_lean < -0.20
        } else {
            pos.l2_lean > 0.20
        };

        // 1) Free-L2 Orderflow Adverse-Selection Profit Lock (fires even at bar >= 1)
        if ur >= self.min_lock_r && pos.l2_toxicity >= self.l2_toxic_lock_thresh && l2_against {
            return ExitDecision {
                action: ExitAction::TakeProfitNow,
                continuation_r: cont_r,
                unrealized_r: ur,
                p_our,
                p_opp,
                reason: format!(
                    "L2 orderflow toxicity ({:.0}%) flipped against position at {:+.2}R — locking profit.",
                    pos.l2_toxicity * 100.0,
                    ur
                ),
            };
        }

        // 2) AI Regime-Flip Exit / Profit-Lock (after min_bars_before_exit)
        if pos.bars_held >= self.min_bars_before_exit {
            let flipped = p_opp >= self.flip_prob && (p_opp - p_our) >= self.flip_gap;
            if flipped {
                let (action, verb) = if ur >= 0.15 {
                    (ExitAction::TakeProfitNow, "banking profit")
                } else {
                    (ExitAction::ExitNow, "cutting trade early")
                };
                return ExitDecision {
                    action,
                    continuation_r: cont_r,
                    unrealized_r: ur,
                    p_our,
                    p_opp,
                    reason: format!(
                        "AI regime flip detected (opposite {:.0}% vs our {:.0}% at {:+.2}R) — {verb}.",
                        p_opp * 100.0,
                        p_our * 100.0,
                        ur
                    ),
                };
            }

            // 3) Learned Bellman Optimal-Stopping Cut / TakeProfit
            if self.value_net.as_ref().is_some_and(|n| n.is_valid()) {
                if ur >= self.min_lock_r && cont_r < self.profit_val_thresh {
                    return ExitDecision {
                        action: ExitAction::TakeProfitNow,
                        continuation_r: cont_r,
                        unrealized_r: ur,
                        p_our,
                        p_opp,
                        reason: format!(
                            "AI continuation value turned negative ({cont_r:+.2}R) while up {:+.2}R — locking profit.",
                            ur
                        ),
                    };
                }
                if ur < 0.0 && cont_r < self.cut_val_thresh {
                    return ExitDecision {
                        action: ExitAction::ExitNow,
                        continuation_r: cont_r,
                        unrealized_r: ur,
                        p_our,
                        p_opp,
                        reason: format!(
                            "AI continuation value deteriorated ({cont_r:+.2}R) at {:+.2}R — cutting before full -1R stop.",
                            ur
                        ),
                    };
                }
            }
        }

        // 3b) Lot-aware Partial Take-Profit + Breakeven (only when account holds >= 2 * lot_step)
        let risk = pos.initial_risk.max(1e-9);
        let tighten = |candidate_sl: f64| -> Option<f64> {
            // Strictly monotonic: NEVER widen the broker's hard stop!
            if pos.is_long {
                if candidate_sl > pos.stop_loss + 1e-9 && candidate_sl < pos.current_price {
                    Some(candidate_sl)
                } else {
                    None
                }
            } else if candidate_sl < pos.stop_loss - 1e-9 && candidate_sl > pos.current_price {
                Some(candidate_sl)
            } else {
                None
            }
        };

        if self.partial_trigger_r > 0.0
            && !pos.partial_taken
            && ur >= self.partial_trigger_r
            && pos.lot_step > 0.0
            && pos.lots + 1e-9 >= 2.0 * pos.lot_step
        {
            let be_sl = if pos.is_long {
                pos.entry_price + 0.05 * risk
            } else {
                pos.entry_price - 0.05 * risk
            };
            let new_sl = tighten(be_sl).unwrap_or(pos.stop_loss);
            return ExitDecision {
                action: ExitAction::PartialTakeProfit {
                    close_frac: self.partial_close_frac.clamp(0.25, 0.75),
                    new_sl,
                },
                continuation_r: cont_r,
                unrealized_r: ur,
                p_our,
                p_opp,
                reason: format!(
                    "Reached {:+.2}R with {:.2} lots — banking {:.0}% partial and moving stop to breakeven.",
                    ur,
                    pos.lots,
                    self.partial_close_frac * 100.0
                ),
            };
        }

        // 4) AI Runner Extension & Monotonic Trailing Stop / Breakeven Shield

        if ur >= self.runner_trigger_r && p_our >= self.runner_prob {
            let trail_sl_cand = if pos.is_long {
                pos.current_price - self.trail_dist_r * risk
            } else {
                pos.current_price + self.trail_dist_r * risk
            };
            let new_sl = tighten(trail_sl_cand).unwrap_or(pos.stop_loss);
            let target_tp = if pos.is_long {
                pos.entry_price + self.runner_tp_r * risk
            } else {
                pos.entry_price - self.runner_tp_r * risk
            };
            let extends = if pos.is_long {
                target_tp > pos.take_profit + 1e-9
            } else {
                target_tp < pos.take_profit - 1e-9
            };
            if extends || (new_sl - pos.stop_loss).abs() > 1e-9 {
                return ExitDecision {
                    action: ExitAction::ExtendRunner {
                        new_sl,
                        new_tp: if extends { target_tp } else { pos.take_profit },
                    },
                    continuation_r: cont_r,
                    unrealized_r: ur,
                    p_our,
                    p_opp,
                    reason: format!(
                        "AI conviction remains strong ({:.0}% at {:+.2}R) — trailing stop and extending runner.",
                        p_our * 100.0,
                        ur
                    ),
                };
            }
        }

        if ur >= self.trail_start_r {
            let cand = if pos.is_long {
                pos.current_price - self.trail_dist_r * risk
            } else {
                pos.current_price + self.trail_dist_r * risk
            };
            if let Some(new_sl) = tighten(cand) {
                return ExitDecision {
                    action: ExitAction::TightenStop { new_sl },
                    continuation_r: cont_r,
                    unrealized_r: ur,
                    p_our,
                    p_opp,
                    reason: format!(
                        "Up {:+.2}R — ratcheting stop monotonically to lock gains.",
                        ur
                    ),
                };
            }
        }

        if ur >= self.be_trigger_r || pos.max_favorable_r >= self.be_trigger_r {
            let be_sl = if pos.is_long {
                pos.entry_price + 0.05 * risk
            } else {
                pos.entry_price - 0.05 * risk
            };
            if let Some(new_sl) = tighten(be_sl) {
                return ExitDecision {
                    action: ExitAction::TightenStop { new_sl },
                    continuation_r: cont_r,
                    unrealized_r: ur,
                    p_our,
                    p_opp,
                    reason: format!(
                        "Reached {:+.2}R MFE — moving hard stop to breakeven (+0.05R).",
                        pos.max_favorable_r.max(ur)
                    ),
                };
            }
        }

        ExitDecision {
            action: ExitAction::Hold,
            continuation_r: cont_r,
            unrealized_r: ur,
            p_our,
            p_opp,
            reason: format!(
                "Thesis intact (our {:.0}% vs opp {:.0}%, cont {:+.2}R) — holding with hard SL/TP.",
                p_our * 100.0,
                p_opp * 100.0,
                cont_r
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nexus_kernel::ControlState;

    fn mk_pos(ur_price: f64, bars_held: usize) -> OpenPositionState {
        OpenPositionState {
            is_long: true,
            entry_price: 100.0,
            current_price: ur_price,
            stop_loss: 98.0,
            take_profit: 104.0,
            initial_risk: 2.0,
            bar_scale: 1.33,
            bars_held,
            max_horizon_bars: 16,
            max_favorable_r: ((ur_price - 100.0) / 2.0).max(0.0),
            max_adverse_r: ((ur_price - 100.0) / 2.0).min(0.0),
            entry_prob: 0.55,
            current_spread: 0.0,
            l2_toxicity: 0.0,
            l2_lean: 0.0,
            lots: 0.02,
            lot_step: 0.01,
            partial_taken: false,
        }
    }

    fn mk_ai(probs: [f64; 3]) -> NexusOutput {
        NexusOutput {
            probs,
            pred_vol: 1.5,
            loops_used: 4,
            engram_gate_mean: 0.5,
            state: ControlState::DeepRefined,
        }
    }

    #[test]
    fn regime_flip_cuts_loser_early_and_locks_winner_before_reversal() {
        let pol = NexusExitPolicy::default();
        // Losing -0.4R and AI flipped strongly bearish -> ExitNow instead of full -1.0R stop!
        let d_cut = pol.evaluate(&mk_pos(99.2, 3), &mk_ai([0.20, 0.54, 0.26]));
        assert_eq!(d_cut.action, ExitAction::ExitNow);

        // Winning +0.7R and AI flipped strongly bearish -> TakeProfitNow!
        let d_lock = pol.evaluate(&mk_pos(101.4, 3), &mk_ai([0.22, 0.52, 0.26]));
        assert_eq!(d_lock.action, ExitAction::TakeProfitNow);
    }

    #[test]
    fn strong_ai_conviction_extends_runner_and_never_widens_stop() {
        let pol = NexusExitPolicy::default();
        let pos = mk_pos(102.8, 4); // +1.4R
        let d = pol.evaluate(&pos, &mk_ai([0.58, 0.16, 0.26]));
        match d.action {
            ExitAction::ExtendRunner { new_sl, new_tp } => {
                assert!(new_sl > pos.stop_loss, "SL must strictly tighten");
                assert!(new_tp > pos.take_profit, "TP must extend for strong runner");
            }
            other => panic!("expected ExtendRunner, got {other:?}"),
        }
    }

    #[test]
    fn l2_adverse_toxicity_locks_profit_immediately() {
        let pol = NexusExitPolicy::default();
        let mut pos = mk_pos(101.2, 1); // +0.6R
        pos.l2_toxicity = 0.80;
        pos.l2_lean = -0.45; // aggressive selling against our long!
        let d = pol.evaluate(&pos, &mk_ai([0.40, 0.30, 0.30]));
        assert_eq!(d.action, ExitAction::TakeProfitNow);
    }

    #[test]
    fn micro_account_sizer_blocks_oversized_min_lot_and_gates_partials() {
        // $100 account where 0.01 lot stop = $20 (20% risk > 5% cap) -> safely blocked!
        let unsafe_plan = size_for_account(100.0, 2.0, 2000.0, 0.01, 0.01, 5.0);
        assert!(!unsafe_plan.allowed);
        assert_eq!(unsafe_plan.lots, 0.0);

        // $100 account on FX where 0.01 lot stop = $3 (3% risk <= 5% cap) -> allowed, single-lot (no partials)
        let micro_plan = size_for_account(100.0, 2.0, 300.0, 0.01, 0.01, 5.0);
        assert!(micro_plan.allowed);
        assert_eq!(micro_plan.lots, 0.01);
        assert!(!micro_plan.can_take_partials);

        // $2,500 account at 2% risk ($50) on $300/lot stop -> 0.16 lots, partials enabled!
        let mid_plan = size_for_account(2500.0, 2.0, 300.0, 0.01, 0.01, 5.0);
        assert!(mid_plan.allowed);
        assert!(mid_plan.lots >= 0.15);
        assert!(mid_plan.can_take_partials);

        // Policy emits PartialTakeProfit only when lots >= 2*lot_step
        let mut pol = NexusExitPolicy::default();
        pol.partial_trigger_r = 1.0;
        let mut pos_2 = mk_pos(102.2, 3); // +1.1R, 0.02 lots
        pos_2.lots = 0.02;
        assert!(matches!(
            pol.evaluate(&pos_2, &mk_ai([0.45, 0.20, 0.35])).action,
            ExitAction::PartialTakeProfit { .. }
        ));
        let mut pos_1 = mk_pos(102.2, 3);
        pos_1.lots = 0.01; // micro 0.01 lot -> cannot split, falls back cleanly to TightenStop
        assert!(matches!(
            pol.evaluate(&pos_1, &mk_ai([0.45, 0.20, 0.35])).action,
            ExitAction::TightenStop { .. }
        ));
    }
}
