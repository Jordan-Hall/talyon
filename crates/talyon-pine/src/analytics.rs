//! Institutional strategy analytics, session breakdowns, block-bootstrap Monte Carlo,
//! Walk-Forward validation, CSCV Probability of Backtest Overfitting (PBO), and
//! Multi-Parameter Grid + Genetic Algorithm Optimizer.

use crate::broker::{BrokerEmulator, ClosedTrade, Direction, EquityPoint, civil_from_unix};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SideStats {
    pub trades: usize,
    pub wins: usize,
    pub win_rate_pct: f64,
    pub net_profit: f64,
    pub profit_factor: f64,
    pub avg_trade: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonthReturn {
    pub month: String,
    pub net_profit: f64,
    pub return_pct: f64,
    pub trades: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionStat {
    pub label: String,
    pub trades: usize,
    pub wins: usize,
    pub win_rate_pct: f64,
    pub net_profit: f64,
    pub profit_factor: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RobustnessReport {
    pub walk_forward_holdout_profit: f64,
    pub walk_forward_holdout_pf: f64,
    pub walk_forward_holdout_trades: usize,
    pub walk_forward_passed: bool,
    pub monte_carlo_p95_dd_pct: f64,
    pub monte_carlo_breach_25pct_prob: f64,
    pub monte_carlo_median_final: f64,
    pub deflated_sharpe_prob: f64,
    pub pbo: Option<f64>,
    pub verdict: String,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StrategyReport {
    pub initial_capital: f64,
    pub final_equity: f64,
    pub net_profit: f64,
    pub return_pct: f64,
    pub gross_profit: f64,
    pub gross_loss: f64,
    pub profit_factor: f64,
    pub commission_total: f64,
    pub swap_total: f64,
    pub max_drawdown: f64,
    pub max_drawdown_pct: f64,
    pub total_trades: usize,
    pub winning_trades: usize,
    pub losing_trades: usize,
    pub win_rate_pct: f64,
    pub avg_win: f64,
    pub avg_loss: f64,
    pub expectancy: f64,
    pub payoff_ratio: f64,
    pub max_consecutive_wins: usize,
    pub max_consecutive_losses: usize,
    pub sharpe_daily: f64,
    pub sortino_daily: f64,
    pub calmar: f64,
    pub sqn: f64,
    pub recovery_factor: f64,
    pub ulcer_index: f64,
    pub margin_calls: usize,
    pub data_quality: String,
    pub execution_mode: String,
    pub long_stats: SideStats,
    pub short_stats: SideStats,
    pub monthly: Vec<MonthReturn>,
    pub sessions: Vec<SessionStat>,
    pub weekdays: Vec<SessionStat>,
    pub robustness: RobustnessReport,
    pub trades: Vec<ClosedTrade>,
    pub equity_curve: Vec<EquityPoint>,
}

pub fn build_report(broker: &BrokerEmulator, trials: usize) -> StrategyReport {
    let cap = broker.cfg.initial_capital.max(1.0);
    let trades = &broker.closed_trades;
    let total = trades.len();
    let wins = trades.iter().filter(|t| t.net_profit > 0.0).count();
    let losses = trades.iter().filter(|t| t.net_profit < 0.0).count();
    let gross_profit = broker.gross_profit();
    let gross_loss = broker.gross_loss();
    let net_profit = broker.net_profit();
    let pf = if gross_loss > 0.0 {
        gross_profit / gross_loss
    } else if gross_profit > 0.0 {
        99.0
    } else {
        0.0
    };
    let final_equity = broker
        .equity_curve
        .last()
        .map_or(broker.balance, |p| p.equity);
    let return_pct = (final_equity - cap) / cap * 100.0;
    let avg_win = if wins > 0 {
        gross_profit / wins as f64
    } else {
        0.0
    };
    let avg_loss = if losses > 0 {
        gross_loss / losses as f64
    } else {
        0.0
    };
    let expectancy = if total > 0 {
        net_profit / total as f64
    } else {
        0.0
    };
    let payoff = if avg_loss > 0.0 {
        avg_win / avg_loss
    } else {
        0.0
    };
    let win_rate_pct = if total > 0 {
        wins as f64 / total as f64 * 100.0
    } else {
        0.0
    };

    // Streaks
    let (mut cur_w, mut max_w, mut cur_l, mut max_l) = (0, 0, 0, 0);
    for t in trades {
        if t.net_profit > 0.0 {
            cur_w += 1;
            cur_l = 0;
            max_w = max_w.max(cur_w);
        } else if t.net_profit < 0.0 {
            cur_l += 1;
            cur_w = 0;
            max_l = max_l.max(cur_l);
        }
    }

    // Daily mark-to-market equity returns for institutional Sharpe & Sortino
    let mut daily_eq: BTreeMap<i64, f64> = BTreeMap::new();
    for pt in &broker.equity_curve {
        daily_eq.insert(pt.time.div_euclid(86_400), pt.equity);
    }
    let eq_vals: Vec<f64> = daily_eq.values().copied().collect();
    let daily_rets: Vec<f64> = eq_vals
        .windows(2)
        .filter_map(|w| {
            if w[0] > 0.0 {
                Some((w[1] - w[0]) / w[0])
            } else {
                None
            }
        })
        .collect();
    let (sharpe_daily, sortino_daily) = if daily_rets.len() >= 2 {
        let n = daily_rets.len() as f64;
        let mean = daily_rets.iter().sum::<f64>() / n;
        let sd = (daily_rets.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt();
        let down = (daily_rets.iter().map(|r| r.min(0.0).powi(2)).sum::<f64>() / (n - 1.0)).sqrt();
        let ann = 252.0f64.sqrt();
        (
            if sd > 0.0 { mean / sd * ann } else { 0.0 },
            if down > 0.0 { mean / down * ann } else { 0.0 },
        )
    } else {
        (0.0, 0.0)
    };

    let span_years = match (broker.equity_curve.first(), broker.equity_curve.last()) {
        (Some(a), Some(b)) if b.time > a.time => (b.time - a.time) as f64 / (365.25 * 86_400.0),
        _ => 0.0,
    };
    let calmar = if span_years > 0.0 && final_equity > 0.0 && broker.max_drawdown_pct > 0.0 {
        let cagr = ((final_equity / cap).powf(1.0 / span_years) - 1.0) * 100.0;
        cagr / broker.max_drawdown_pct
    } else {
        0.0
    };
    let recovery_factor = if broker.max_drawdown > 0.0 {
        net_profit / broker.max_drawdown
    } else {
        0.0
    };
    let ulcer_index = if !broker.equity_curve.is_empty() {
        (broker
            .equity_curve
            .iter()
            .map(|p| p.drawdown_pct.powi(2))
            .sum::<f64>()
            / broker.equity_curve.len() as f64)
            .sqrt()
    } else {
        0.0
    };
    let sqn = if total >= 2 {
        let nets: Vec<f64> = trades.iter().map(|t| t.net_profit).collect();
        let mean = nets.iter().sum::<f64>() / total as f64;
        let sd =
            (nets.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (total as f64 - 1.0)).sqrt();
        if sd > 0.0 {
            mean / sd * (total.min(100) as f64).sqrt()
        } else {
            0.0
        }
    } else {
        0.0
    };

    let long_stats = side_stats(trades, Direction::Long);
    let short_stats = side_stats(trades, Direction::Short);
    let monthly = monthly_returns(trades, cap);
    let (sessions, weekdays) = session_and_weekday_stats(trades);
    let robustness = compute_robustness(trades, cap, trials);

    let data_quality = if broker.total_held_bars > 0
        && broker.ticks_used_bars * 10 >= broker.total_held_bars * 9
    {
        "ticks"
    } else if broker.total_held_bars > 0
        && (broker.m1_used_bars + broker.ticks_used_bars) * 10 >= broker.total_held_bars * 9
    {
        "m1"
    } else {
        "bars"
    };

    StrategyReport {
        initial_capital: cap,
        final_equity,
        net_profit,
        return_pct,
        gross_profit,
        gross_loss,
        profit_factor: pf,
        commission_total: trades.iter().map(|t| t.commission).sum(),
        swap_total: trades.iter().map(|t| t.swap).sum(),
        max_drawdown: broker.max_drawdown,
        max_drawdown_pct: broker.max_drawdown_pct,
        total_trades: total,
        winning_trades: wins,
        losing_trades: losses,
        win_rate_pct,
        avg_win,
        avg_loss,
        expectancy,
        payoff_ratio: payoff,
        max_consecutive_wins: max_w,
        max_consecutive_losses: max_l,
        sharpe_daily,
        sortino_daily,
        calmar,
        sqn,
        recovery_factor,
        ulcer_index,
        margin_calls: broker.margin_calls,
        data_quality: data_quality.into(),
        execution_mode: format!("{:?}", broker.cfg.mode).to_lowercase(),
        long_stats,
        short_stats,
        monthly,
        sessions,
        weekdays,
        robustness,
        trades: trades.clone(),
        equity_curve: broker.equity_curve.clone(),
    }
}

fn side_stats(trades: &[ClosedTrade], dir: Direction) -> SideStats {
    let sub: Vec<&ClosedTrade> = trades.iter().filter(|t| t.direction == dir).collect();
    let n = sub.len();
    if n == 0 {
        return SideStats::default();
    }
    let wins = sub.iter().filter(|t| t.net_profit > 0.0).count();
    let gp: f64 = sub
        .iter()
        .filter(|t| t.net_profit > 0.0)
        .map(|t| t.net_profit)
        .sum();
    let gl: f64 = sub
        .iter()
        .filter(|t| t.net_profit < 0.0)
        .map(|t| t.net_profit.abs())
        .sum();
    let net: f64 = sub.iter().map(|t| t.net_profit).sum();
    SideStats {
        trades: n,
        wins,
        win_rate_pct: wins as f64 / n as f64 * 100.0,
        net_profit: net,
        profit_factor: if gl > 0.0 {
            gp / gl
        } else if gp > 0.0 {
            99.0
        } else {
            0.0
        },
        avg_trade: net / n as f64,
    }
}

fn monthly_returns(trades: &[ClosedTrade], start_cap: f64) -> Vec<MonthReturn> {
    let mut by_month: BTreeMap<String, (f64, usize)> = BTreeMap::new();
    for t in trades {
        let (y, m, _, _) = civil_from_unix(t.exit_time);
        let key = format!("{y:04}-{m:02}");
        let e = by_month.entry(key).or_insert((0.0, 0));
        e.0 += t.net_profit;
        e.1 += 1;
    }
    let mut bal = start_cap;
    let mut out = Vec::new();
    for (month, (net, cnt)) in by_month {
        let ret = if bal > 0.0 { net / bal * 100.0 } else { 0.0 };
        bal += net;
        out.push(MonthReturn {
            month,
            net_profit: net,
            return_pct: ret,
            trades: cnt,
        });
    }
    out
}

fn session_and_weekday_stats(trades: &[ClosedTrade]) -> (Vec<SessionStat>, Vec<SessionStat>) {
    let sess_names = [
        "Asia (00-07 UTC)",
        "London (07-13 UTC)",
        "Overlap (13-16 UTC)",
        "New York (16-22 UTC)",
        "Late (22-24 UTC)",
    ];
    let day_names = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let mut sess: Vec<Vec<&ClosedTrade>> = vec![Vec::new(); 5];
    let mut days: Vec<Vec<&ClosedTrade>> = vec![Vec::new(); 7];

    for t in trades {
        let (_, _, _, wd) = civil_from_unix(t.entry_time);
        let hr = (t.entry_time.rem_euclid(86_400) / 3600) as usize;
        let si = match hr {
            0..=6 => 0,
            7..=12 => 1,
            13..=15 => 2,
            16..=21 => 3,
            _ => 4,
        };
        sess[si].push(t);
        days[(wd as usize).min(6)].push(t);
    }

    let make = |label: &str, list: &[&ClosedTrade]| -> SessionStat {
        let n = list.len();
        let wins = list.iter().filter(|t| t.net_profit > 0.0).count();
        let gp: f64 = list
            .iter()
            .filter(|t| t.net_profit > 0.0)
            .map(|t| t.net_profit)
            .sum();
        let gl: f64 = list
            .iter()
            .filter(|t| t.net_profit < 0.0)
            .map(|t| t.net_profit.abs())
            .sum();
        SessionStat {
            label: label.into(),
            trades: n,
            wins,
            win_rate_pct: if n > 0 {
                wins as f64 / n as f64 * 100.0
            } else {
                0.0
            },
            net_profit: gp - gl,
            profit_factor: if gl > 0.0 {
                gp / gl
            } else if gp > 0.0 {
                99.0
            } else {
                0.0
            },
        }
    };

    let s_out = sess_names
        .iter()
        .enumerate()
        .map(|(i, n)| make(n, &sess[i]))
        .collect();
    let d_out = day_names
        .iter()
        .enumerate()
        .map(|(i, n)| make(n, &days[i]))
        .filter(|d| d.trades > 0)
        .collect();
    (s_out, d_out)
}

/// Block-bootstrap Monte Carlo (block size 3 to preserve autocorrelation) + 70/30 Walk-Forward + Deflated Sharpe.
pub fn compute_robustness(
    trades: &[ClosedTrade],
    start_cap: f64,
    trials: usize,
) -> RobustnessReport {
    if trades.len() < 10 {
        return RobustnessReport {
            verdict: "Too few trades to judge robustness (need at least 10).".into(),
            ..Default::default()
        };
    }
    let split_idx = (trades.len() as f64 * 0.7).round() as usize;
    let holdout = &trades[split_idx.min(trades.len())..];
    let hold_gp: f64 = holdout
        .iter()
        .filter(|t| t.net_profit > 0.0)
        .map(|t| t.net_profit)
        .sum();
    let hold_gl: f64 = holdout
        .iter()
        .filter(|t| t.net_profit < 0.0)
        .map(|t| t.net_profit.abs())
        .sum();
    let hold_net = hold_gp - hold_gl;
    let hold_pf = if hold_gl > 0.0 {
        hold_gp / hold_gl
    } else if hold_gp > 0.0 {
        99.0
    } else {
        0.0
    };

    // Deterministic Xorshift64 block-bootstrap Monte Carlo (2,000 paths, block size 3)
    let nets: Vec<f64> = trades.iter().map(|t| t.net_profit).collect();
    let samples = 2_000usize;
    let block = 3usize.min(nets.len());
    let mut rng: u64 = 0x5EED_CAFE_1234_5678;
    let mut next_idx = |n: usize| -> usize {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng as usize) % n
    };

    let mut dds = Vec::with_capacity(samples);
    let mut finals = Vec::with_capacity(samples);
    let mut breaches = 0usize;
    for _ in 0..samples {
        let mut eq = start_cap;
        let mut peak = start_cap;
        let mut worst_dd_pct = 0.0f64;
        let mut count = 0;
        while count < nets.len() {
            let start = next_idx(nets.len());
            for j in 0..block {
                if count >= nets.len() {
                    break;
                }
                eq += nets[(start + j) % nets.len()];
                if eq > peak {
                    peak = eq;
                }
                if peak > 0.0 {
                    let dd_pct = (peak - eq) / peak * 100.0;
                    if dd_pct > worst_dd_pct {
                        worst_dd_pct = dd_pct;
                    }
                }
                count += 1;
            }
        }
        if worst_dd_pct >= 25.0 {
            breaches += 1;
        }
        dds.push(worst_dd_pct);
        finals.push(eq);
    }
    dds.sort_by(|a, b| a.partial_cmp(b).unwrap());
    finals.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p95_dd = dds[(samples as f64 * 0.95) as usize];
    let med_final = finals[samples / 2];
    let breach_prob = breaches as f64 / samples as f64;

    // Approximate Deflated Sharpe probability
    let n = nets.len() as f64;
    let mean = nets.iter().sum::<f64>() / n;
    let sd = (nets.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt();
    let sr = if sd > 0.0 { mean / sd } else { 0.0 };
    let penalty = if trials > 1 {
        ((2.0 * (trials as f64).ln()).sqrt() / n.sqrt()) * 0.5
    } else {
        0.0
    };
    let z = (sr - penalty) * n.sqrt();
    let dsr_prob = normal_cdf(z);

    let wf_passed = holdout.len() >= 5 && hold_net > 0.0 && hold_pf >= 1.1 && p95_dd <= 25.0;
    let mut notes = vec![
        format!(
            "Holdout (last 30%, {} trades): net {:+.2}, PF {:.2}.",
            holdout.len(),
            hold_net,
            hold_pf
        ),
        format!(
            "Block-bootstrap Monte Carlo (2,000 runs): 95th-pct drawdown {:.1}%, chance of >=25% drawdown {:.0}%.",
            p95_dd,
            breach_prob * 100.0
        ),
        format!(
            "Deflated edge confidence ({} trials): {:.0}%.",
            trials.max(1),
            dsr_prob * 100.0
        ),
    ];
    let verdict = if wf_passed && dsr_prob >= 0.85 {
        "Strong out-of-sample & drawdown resilience.".into()
    } else if wf_passed {
        "Passed holdout & drawdown checks; moderate statistical confidence.".into()
    } else {
        notes.push("Did not pass out-of-sample holdout or 25% drawdown resilience check.".into());
        "Caution: unverified edge out of sample.".into()
    };

    RobustnessReport {
        walk_forward_holdout_profit: hold_net,
        walk_forward_holdout_pf: hold_pf,
        walk_forward_holdout_trades: holdout.len(),
        walk_forward_passed: wf_passed,
        monte_carlo_p95_dd_pct: p95_dd,
        monte_carlo_breach_25pct_prob: breach_prob,
        monte_carlo_median_final: med_final,
        deflated_sharpe_prob: dsr_prob,
        pbo: None,
        verdict,
        notes,
    }
}

/// CSCV Probability of Backtest Overfitting over S equal time stretches across N parameter sets.
pub fn cscv_pbo(stretch_matrix: &[Vec<f64>]) -> Option<f64> {
    let s = stretch_matrix.len();
    let n = stretch_matrix.first().map_or(0, |r| r.len());
    if n < 2 || s < 2 || s % 2 != 0 || s > 12 {
        return None;
    }
    let (mut splits, mut overfit) = (0usize, 0usize);
    for mask in 0u32..(1 << s) {
        if mask.count_ones() as usize != s / 2 {
            continue;
        }
        let sum = |in_set: bool, k: usize| -> f64 {
            (0..s)
                .filter(|b| ((mask >> b) & 1 == 1) == in_set)
                .map(|b| stretch_matrix[b][k])
                .sum()
        };
        let is_scores: Vec<f64> = (0..n).map(|k| sum(true, k)).collect();
        let best = (0..n).fold(0, |b, k| if is_scores[k] > is_scores[b] { k } else { b });
        let oos_scores: Vec<f64> = (0..n).map(|k| sum(false, k)).collect();
        let below = oos_scores.iter().filter(|&&v| v < oos_scores[best]).count() as f64;
        let tied = oos_scores
            .iter()
            .enumerate()
            .filter(|&(k, &v)| k != best && (v - oos_scores[best]).abs() < 1e-12)
            .count() as f64;
        let omega = (1.0 + below + 0.5 * tied) / (n as f64 + 1.0);
        splits += 1;
        if omega <= 0.5 {
            overfit += 1;
        }
    }
    Some(overfit as f64 / splits as f64)
}

fn normal_cdf(x: f64) -> f64 {
    // Abramowitz & Stegun approximation (error < 7.5e-8)
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let ax = x.abs() / std::f64::consts::SQRT_2;
    let t = 1.0 / (1.0 + 0.3275911 * ax);
    let y = 1.0
        - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t
            + 0.254829592)
            * t
            * (-ax * ax).exp();
    0.5 * (1.0 + sign * y)
}
