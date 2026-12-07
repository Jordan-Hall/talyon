//! Strict Strategy Research Gate, Locked Out-of-Sample Test Window, Look-Ahead
//! Leakage Detector, and Persistent Failure-Lesson Research Memory.
//!
//! Designed so automated research loops and MCP-connected AI agents cannot fool
//! themselves with overfit backtests or look-ahead leakage:
//! - Chronological `60% train / 20% validation / 20% locked test` splitting (never shuffled).
//! - Explicit test-window lock: normal gate evaluations never touch test bars.
//! - Multi-check `ResearchGate` that evaluates every threshold and reports ALL
//!   failed checks with exact numbers (`PASS` or `BLOCK`).
//! - 1-bar signal-shift look-ahead leakage detector.
//! - Persistent `ResearchMemory` of blocked candidates so subsequent research rounds
//!   skip already-disproven families and parameter sets.

use serde::{Deserialize, Serialize};
use talyon_studies::Bar;

/// Chronological train / validation / locked-test split of a bar series.
///
/// The test slice stays private behind [`Self::unlock_test`] so automated
/// optimization loops cannot accidentally peek at out-of-sample data.
#[derive(Debug, Clone, PartialEq)]
pub struct ChronologicalSplit {
    train: Vec<Bar>,
    validation: Vec<Bar>,
    locked_test: Vec<Bar>,
    test_unlocked: bool,
}

impl ChronologicalSplit {
    /// Split `bars` chronologically (default 60% train, 20% validation, 20% locked test).
    /// Bars are sorted by timestamp and deduplicated before splitting.
    pub fn from_bars(bars: &[Bar], train_frac: f64, val_frac: f64) -> Result<Self, String> {
        if bars.len() < 10 {
            return Err(format!(
                "at least 10 bars are required for a 3-way split, got {}",
                bars.len()
            ));
        }
        let tf = train_frac.clamp(0.1, 0.8);
        let vf = val_frac.clamp(0.05, 0.8 - tf + 0.1).min(0.95 - tf);
        let mut clean = bars.to_vec();
        clean.sort_by_key(|b| b.time);
        clean.dedup_by_key(|b| b.time);

        let n = clean.len();
        let train_end = ((n as f64 * tf).floor() as usize).max(1).min(n - 2);
        let val_end = ((n as f64 * (tf + vf)).floor() as usize)
            .max(train_end + 1)
            .min(n - 1);

        Ok(Self {
            train: clean[..train_end].to_vec(),
            validation: clean[train_end..val_end].to_vec(),
            locked_test: clean[val_end..].to_vec(),
            test_unlocked: false,
        })
    }

    /// Standard 60 / 20 / 20 chronological split.
    pub fn standard(bars: &[Bar]) -> Result<Self, String> {
        Self::from_bars(bars, 0.60, 0.20)
    }

    pub fn train(&self) -> &[Bar] {
        &self.train
    }

    pub fn validation(&self) -> &[Bar] {
        &self.validation
    }

    /// Number of bars held in the locked test window (without exposing prices).
    pub fn locked_test_len(&self) -> usize {
        self.locked_test.len()
    }

    pub fn is_test_unlocked(&self) -> bool {
        self.test_unlocked
    }

    /// Explicitly unlock the out-of-sample test window for a single final audit.
    pub fn unlock_test(&mut self) -> &[Bar] {
        self.test_unlocked = true;
        &self.locked_test
    }
}

/// Hard thresholds enforced by [`evaluate_gate`]. Kept in one struct so thresholds
/// are explicit, auditable, and never silently loosened.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GateThresholds {
    /// Minimum return (%) required on train window.
    pub min_train_return_pct: f64,
    /// Minimum return (%) required on validation window.
    pub min_val_return_pct: f64,
    /// Maximum allowed gap `|train_return_pct - val_return_pct|` (percentage points).
    pub max_train_val_gap_pct: f64,
    /// Maximum allowed drawdown (%) on validation window.
    pub max_val_drawdown_pct: f64,
    /// Minimum closed trades required on validation window.
    pub min_val_trades: usize,
    /// Minimum round-trip / per-side fee in basis points enforced during backtest.
    pub min_fee_bps_per_side: f64,
    /// Maximum allowed look-ahead degradation ratio before flagging leakage.
    pub max_lookahead_sensitivity: Option<f64>,
}

impl Default for GateThresholds {
    fn default() -> Self {
        Self {
            min_train_return_pct: 0.0,
            min_val_return_pct: 0.0,
            max_train_val_gap_pct: 2.0,
            max_val_drawdown_pct: 1.5,
            min_val_trades: 2,
            min_fee_bps_per_side: 2.0,
            max_lookahead_sensitivity: None,
        }
    }
}

/// Metrics produced by evaluating one strategy candidate on train + validation only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandidateMetrics {
    pub name: String,
    pub family: String,
    #[serde(default)]
    pub params: serde_json::Value,
    pub train_return_pct: f64,
    pub val_return_pct: f64,
    pub val_max_drawdown_pct: f64,
    pub val_trades: usize,
    pub fee_bps_per_side: f64,
    #[serde(default)]
    pub shifted_val_return_pct: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum GateVerdict {
    Pass,
    Block,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FailedCheck {
    pub rule: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GateReport {
    pub candidate: String,
    pub family: String,
    pub verdict: GateVerdict,
    pub failed_checks: Vec<FailedCheck>,
    pub metrics: CandidateMetrics,
}

/// Evaluate a candidate against ALL thresholds and return every failed rule.
pub fn evaluate_gate(metrics: &CandidateMetrics, cfg: &GateThresholds) -> GateReport {
    let mut failed = Vec::new();

    if !metrics.train_return_pct.is_finite() || metrics.train_return_pct <= cfg.min_train_return_pct
    {
        failed.push(FailedCheck {
            rule: "train_return".into(),
            detail: format!(
                "train return {:.2}% <= {:.2}%",
                metrics.train_return_pct, cfg.min_train_return_pct
            ),
        });
    }
    if !metrics.val_return_pct.is_finite() || metrics.val_return_pct <= cfg.min_val_return_pct {
        failed.push(FailedCheck {
            rule: "val_return".into(),
            detail: format!(
                "validation return {:.2}% <= {:.2}%",
                metrics.val_return_pct, cfg.min_val_return_pct
            ),
        });
    }
    let gap = (metrics.train_return_pct - metrics.val_return_pct).abs();
    if !gap.is_finite() || gap > cfg.max_train_val_gap_pct {
        failed.push(FailedCheck {
            rule: "overfit_gap".into(),
            detail: format!(
                "train/val gap {:.2}pp > {:.2}pp (train {:.2}%, val {:.2}%)",
                gap, cfg.max_train_val_gap_pct, metrics.train_return_pct, metrics.val_return_pct
            ),
        });
    }
    if !metrics.val_max_drawdown_pct.is_finite()
        || metrics.val_max_drawdown_pct > cfg.max_val_drawdown_pct
    {
        failed.push(FailedCheck {
            rule: "val_drawdown".into(),
            detail: format!(
                "validation max drawdown {:.2}% > {:.2}%",
                metrics.val_max_drawdown_pct, cfg.max_val_drawdown_pct
            ),
        });
    }
    if metrics.val_trades < cfg.min_val_trades {
        failed.push(FailedCheck {
            rule: "val_trades".into(),
            detail: format!(
                "validation trades {} < {}",
                metrics.val_trades, cfg.min_val_trades
            ),
        });
    }
    if !metrics.fee_bps_per_side.is_finite() || metrics.fee_bps_per_side < cfg.min_fee_bps_per_side
    {
        failed.push(FailedCheck {
            rule: "fees".into(),
            detail: format!(
                "fee {:.2} bps/side < minimum {:.2} bps/side",
                metrics.fee_bps_per_side, cfg.min_fee_bps_per_side
            ),
        });
    }
    if let (Some(max_sens), Some(shifted)) = (
        cfg.max_lookahead_sensitivity,
        metrics.shifted_val_return_pct,
    ) {
        let drop = metrics.val_return_pct - shifted;
        if drop > max_sens {
            failed.push(FailedCheck {
                rule: "lookahead_sensitivity".into(),
                detail: format!(
                    "1-bar delay collapsed val return by {:.2}pp ({:.2}% -> {:.2}%)",
                    drop, metrics.val_return_pct, shifted
                ),
            });
        }
    }

    let verdict = if failed.is_empty() {
        GateVerdict::Pass
    } else {
        GateVerdict::Block
    };
    GateReport {
        candidate: metrics.name.clone(),
        family: metrics.family.clone(),
        verdict,
        failed_checks: failed,
        metrics: metrics.clone(),
    }
}

/// Simple next-bar-open backtest of a discrete position signal series (`-1`, `0`, `+1`)
/// with explicit per-side fees (bps). Signal at bar `t` executes at `bars[t + 1].open`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalBacktestResult {
    pub return_pct: f64,
    pub max_drawdown_pct: f64,
    pub trades: usize,
}

pub fn backtest_signals_next_open(
    bars: &[Bar],
    signals: &[i8],
    fee_bps_per_side: f64,
) -> SignalBacktestResult {
    if bars.len() < 2 || signals.is_empty() {
        return SignalBacktestResult {
            return_pct: 0.0,
            max_drawdown_pct: 0.0,
            trades: 0,
        };
    }
    let fee_frac = (fee_bps_per_side.max(0.0)) / 10_000.0;
    let n = bars.len().min(signals.len());
    let mut equity = 1.0_f64;
    let mut peak = 1.0_f64;
    let mut max_dd = 0.0_f64;
    let mut pos: i8 = 0;
    let mut entry_px = 0.0_f64;
    let mut trades = 0usize;

    for t in 0..(n - 1) {
        let target = signals[t].clamp(-1, 1);
        let fill_px = bars[t + 1].open;
        if fill_px <= 0.0 || !fill_px.is_finite() {
            continue;
        }
        if target != pos {
            if pos != 0 && entry_px > 0.0 {
                let raw = (fill_px - entry_px) / entry_px * (pos as f64);
                equity *= (1.0 + raw) * (1.0 - fee_frac);
                trades += 1;
            }
            if target != 0 {
                equity *= 1.0 - fee_frac;
                entry_px = fill_px;
            } else {
                entry_px = 0.0;
            }
            pos = target;
        }
        let mtm = if pos != 0 && entry_px > 0.0 {
            let mark = bars[t + 1].close;
            equity * (1.0 + (mark - entry_px) / entry_px * (pos as f64))
        } else {
            equity
        };
        if mtm > peak {
            peak = mtm;
        }
        if peak > 0.0 {
            let dd = (peak - mtm) / peak * 100.0;
            if dd > max_dd {
                max_dd = dd;
            }
        }
    }
    if pos != 0 && entry_px > 0.0 {
        let last_px = bars[n - 1].close;
        if last_px > 0.0 && last_px.is_finite() {
            let raw = (last_px - entry_px) / entry_px * (pos as f64);
            equity *= (1.0 + raw) * (1.0 - fee_frac);
            trades += 1;
        }
    }
    SignalBacktestResult {
        return_pct: (equity - 1.0) * 100.0,
        max_drawdown_pct: max_dd,
        trades,
    }
}

/// 1-bar look-ahead leakage audit: shifts every signal right by 1 bar (`[0, s0, s1, ...]`)
/// and compares normal vs shifted performance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LookaheadAudit {
    pub baseline_return_pct: f64,
    pub shifted_return_pct: f64,
    pub return_delta_pct: f64,
    pub shifted_changes_result: bool,
    pub suspected_leak: bool,
}

pub fn audit_lookahead(
    bars: &[Bar],
    signals: &[i8],
    fee_bps_per_side: f64,
    leak_drop_threshold_pct: f64,
) -> LookaheadAudit {
    let base = backtest_signals_next_open(bars, signals, fee_bps_per_side);
    let mut shifted = Vec::with_capacity(signals.len());
    if !signals.is_empty() {
        shifted.push(0);
        shifted.extend_from_slice(&signals[..signals.len() - 1]);
    }
    let delayed = backtest_signals_next_open(bars, &shifted, fee_bps_per_side);
    let delta = base.return_pct - delayed.return_pct;
    LookaheadAudit {
        baseline_return_pct: base.return_pct,
        shifted_return_pct: delayed.return_pct,
        return_delta_pct: delta,
        shifted_changes_result: (delta).abs() > 1e-9 || base.trades != delayed.trades,
        suspected_leak: base.return_pct > 0.0 && delta > leak_drop_threshold_pct,
    }
}

/// One structured failure lesson stored in [`ResearchMemory`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResearchLesson {
    pub round: u32,
    pub candidate: String,
    pub family: String,
    #[serde(default)]
    pub params: serde_json::Value,
    pub failed_rules: Vec<String>,
    pub summary: String,
    pub train_return_pct: f64,
    pub val_return_pct: f64,
    pub val_max_drawdown_pct: f64,
    pub val_trades: usize,
    pub recorded_ms: i64,
}

/// Persistent failure-lesson memory for self-improving research loops & MCP agents.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ResearchMemory {
    pub lessons: Vec<ResearchLesson>,
}

impl ResearchMemory {
    pub fn record_report(
        &mut self,
        round: u32,
        report: &GateReport,
        now_ms: i64,
    ) -> Option<&ResearchLesson> {
        if report.verdict == GateVerdict::Pass {
            return None;
        }
        let failed_rules: Vec<String> = report
            .failed_checks
            .iter()
            .map(|c| c.rule.clone())
            .collect();
        let reasons: Vec<String> = report
            .failed_checks
            .iter()
            .map(|c| c.detail.clone())
            .collect();
        let summary = format!(
            "BLOCK {} ({}): {}",
            report.candidate,
            report.family,
            reasons.join("; ")
        );
        self.lessons.push(ResearchLesson {
            round,
            candidate: report.candidate.clone(),
            family: report.family.clone(),
            params: report.metrics.params.clone(),
            failed_rules,
            summary,
            train_return_pct: report.metrics.train_return_pct,
            val_return_pct: report.metrics.val_return_pct,
            val_max_drawdown_pct: report.metrics.val_max_drawdown_pct,
            val_trades: report.metrics.val_trades,
            recorded_ms: now_ms,
        });
        self.lessons.last()
    }

    /// True if an identical `(family, params)` candidate already failed before.
    pub fn already_failed(&self, family: &str, params: &serde_json::Value) -> bool {
        self.lessons
            .iter()
            .any(|l| l.family.eq_ignore_ascii_case(family) && &l.params == params)
    }

    /// Lessons for a given strategy family, newest first.
    pub fn for_family(&self, family: &str) -> Vec<&ResearchLesson> {
        self.lessons
            .iter()
            .rev()
            .filter(|l| l.family.eq_ignore_ascii_case(family))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trend_bars(n: usize) -> Vec<Bar> {
        (0..n)
            .map(|i| {
                let p = 100.0 + i as f64 * 0.5;
                Bar {
                    time: 1_700_000_000 + (i as i64) * 300,
                    open: p,
                    high: p + 0.4,
                    low: p - 0.2,
                    close: p + 0.3,
                    volume: 100.0,
                }
            })
            .collect()
    }

    #[test]
    fn chronological_split_locks_test_window_until_explicitly_unlocked() {
        let bars = trend_bars(100);
        let mut split = ChronologicalSplit::standard(&bars).unwrap();
        assert_eq!(split.train().len(), 60);
        assert_eq!(split.validation().len(), 20);
        assert_eq!(split.locked_test_len(), 20);
        assert!(!split.is_test_unlocked());
        assert!(split.train().last().unwrap().time < split.validation()[0].time);
        let test = split.unlock_test();
        assert_eq!(test.len(), 20);
        assert!(split.is_test_unlocked());
    }

    #[test]
    fn gate_reports_all_failed_checks_and_records_memory_lesson() {
        let m = CandidateMetrics {
            name: "ema_9_21".into(),
            family: "ema_cross".into(),
            params: serde_json::json!({"fast": 9, "slow": 21}),
            train_return_pct: 4.5,
            val_return_pct: -0.3,
            val_max_drawdown_pct: 2.4,
            val_trades: 1,
            fee_bps_per_side: 0.0,
            shifted_val_return_pct: None,
        };
        let rep = evaluate_gate(&m, &GateThresholds::default());
        assert_eq!(rep.verdict, GateVerdict::Block);
        let rules: Vec<&str> = rep.failed_checks.iter().map(|c| c.rule.as_str()).collect();
        assert_eq!(
            rules,
            vec![
                "val_return",
                "overfit_gap",
                "val_drawdown",
                "val_trades",
                "fees"
            ]
        );

        let mut mem = ResearchMemory::default();
        assert!(mem.record_report(1, &rep, 1000).is_some());
        assert!(mem.already_failed("ema_cross", &serde_json::json!({"fast": 9, "slow": 21})));
        assert!(!mem.already_failed("ema_cross", &serde_json::json!({"fast": 12, "slow": 26})));
    }

    #[test]
    fn fees_reduce_return_and_shifting_signals_changes_result() {
        let bars = trend_bars(30);
        let mut sigs = vec![0i8; 30];
        for i in 2..25 {
            sigs[i] = if i % 4 < 2 { 1 } else { 0 };
        }
        let no_fee = backtest_signals_next_open(&bars, &sigs, 0.0);
        let with_fee = backtest_signals_next_open(&bars, &sigs, 10.0);
        assert!(with_fee.return_pct < no_fee.return_pct);
        assert!(with_fee.trades >= 5);

        let audit = audit_lookahead(&bars, &sigs, 2.0, 5.0);
        assert!(audit.shifted_changes_result);
    }
}
