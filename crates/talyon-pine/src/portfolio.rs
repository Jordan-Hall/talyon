//! Multi-market portfolio backtester, rolling walk-forward consistency matrix,
//! pairwise return correlation grid, and bar-level MAE / MFE exit diagnostics.

use crate::analytics::StrategyReport;
use crate::broker::{ClosedTrade, Direction, StrategyConfig};
use crate::{BacktestRequest, Bar, Limits, backtest};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolSeries {
    pub symbol: String,
    #[serde(default)]
    pub tf: String,
    pub bars: Vec<Bar>,
    #[serde(default)]
    pub spread: Option<f64>,
    #[serde(default)]
    pub point_value: Option<f64>,
}

/// Bar-level Maximum Adverse Excursion (MAE) & Maximum Favourable Excursion (MFE) for one trade.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradeExcursion {
    pub trade_id: usize,
    pub symbol: String,
    pub direction: Direction,
    pub net_profit: f64,
    pub mae_price: f64,
    pub mfe_price: f64,
    pub mae_pct: f64,
    pub mfe_pct: f64,
    /// Realized move divided by MFE (0..1 for winners).
    pub exit_efficiency: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ExcursionSummary {
    pub avg_mae_pct: f64,
    pub avg_mfe_pct: f64,
    pub avg_win_mae_pct: f64,
    pub avg_loss_mfe_pct: f64,
    /// Average MFE divided by average MAE (> 1.5 indicates favourable trade excursion).
    pub edge_ratio: f64,
    /// Mean exit capture ratio (0.0..1.0) across winning trades.
    pub avg_exit_efficiency: f64,
    /// 90th-percentile adverse excursion of winning trades (%): data-driven stop guide.
    pub suggested_stop_mae_p90_pct: f64,
    /// Median favourable excursion of winning trades (%): data-driven target guide.
    pub suggested_tp_mfe_p50_pct: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trades: Vec<TradeExcursion>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortfolioSymbolResult {
    pub symbol: String,
    pub net_profit: f64,
    pub net_profit_pct: f64,
    pub trades: usize,
    pub win_rate_pct: f64,
    pub profit_factor: f64,
    pub max_drawdown_pct: f64,
    pub sharpe: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortfolioCorrelation {
    pub symbol_a: String,
    pub symbol_b: String,
    pub correlation: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortfolioReport {
    pub symbols: Vec<PortfolioSymbolResult>,
    pub correlations: Vec<PortfolioCorrelation>,
    pub total_net_profit: f64,
    pub total_net_profit_pct: f64,
    pub portfolio_max_dd_pct: f64,
    pub portfolio_sharpe: f64,
    pub diversification_ratio: f64,
    pub excursions: ExcursionSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WalkForwardWindow {
    pub fold: usize,
    pub is_bars: usize,
    pub oos_bars: usize,
    pub is_return_pct: f64,
    pub oos_return_pct: f64,
    pub is_sharpe: f64,
    pub oos_sharpe: f64,
    pub oos_profit_factor: f64,
    pub oos_trades: usize,
    pub passed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RollingWalkForwardReport {
    pub windows: Vec<WalkForwardWindow>,
    pub passed_windows: usize,
    pub total_windows: usize,
    pub stability_score_pct: f64,
    pub avg_oos_sharpe: f64,
    pub avg_oos_profit_factor: f64,
    pub oos_degradation_ratio: f64,
    pub verdict: String,
}

/// Compute exact bar-level MAE / MFE and exit-capture diagnostics for a closed trade list.
pub fn compute_excursions(symbol: &str, bars: &[Bar], trades: &[ClosedTrade]) -> ExcursionSummary {
    if bars.is_empty() || trades.is_empty() {
        return ExcursionSummary::default();
    }
    let mut rows = Vec::with_capacity(trades.len());
    for (idx, t) in trades.iter().enumerate() {
        let from = t.entry_bar.min(bars.len().saturating_sub(1));
        let to = t.exit_bar.min(bars.len().saturating_sub(1)).max(from);
        let mut mae = 0.0f64;
        let mut mfe = 0.0f64;
        for b in &bars[from..=to] {
            match t.direction {
                Direction::Long => {
                    mae = mae.max((t.entry_price - b.low).max(0.0));
                    mfe = mfe.max((b.high - t.entry_price).max(0.0));
                }
                Direction::Short => {
                    mae = mae.max((b.high - t.entry_price).max(0.0));
                    mfe = mfe.max((t.entry_price - b.low).max(0.0));
                }
            }
        }
        let base = t.entry_price.abs().max(1e-9);
        let mae_pct = mae / base * 100.0;
        let mfe_pct = mfe / base * 100.0;
        let realized = match t.direction {
            Direction::Long => t.exit_price - t.entry_price,
            Direction::Short => t.entry_price - t.exit_price,
        };
        let eff = if mfe > 1e-12 {
            (realized / mfe).clamp(0.0, 1.0)
        } else {
            0.0
        };
        rows.push(TradeExcursion {
            trade_id: idx + 1,
            symbol: symbol.to_string(),
            direction: t.direction,
            net_profit: t.net_profit,
            mae_price: mae,
            mfe_price: mfe,
            mae_pct,
            mfe_pct,
            exit_efficiency: eff,
        });
    }
    summarize_excursions(rows)
}

fn summarize_excursions(rows: Vec<TradeExcursion>) -> ExcursionSummary {
    if rows.is_empty() {
        return ExcursionSummary::default();
    }
    let mean = |vals: &[f64]| -> f64 {
        if vals.is_empty() {
            0.0
        } else {
            vals.iter().sum::<f64>() / vals.len() as f64
        }
    };
    let percentile = |mut vals: Vec<f64>, p: f64| -> f64 {
        if vals.is_empty() {
            return 0.0;
        }
        vals.sort_by(|a, b| a.total_cmp(b));
        let idx = ((vals.len() - 1) as f64 * p).round() as usize;
        vals[idx.min(vals.len() - 1)]
    };

    let all_mae: Vec<f64> = rows.iter().map(|r| r.mae_pct).collect();
    let all_mfe: Vec<f64> = rows.iter().map(|r| r.mfe_pct).collect();
    let winners: Vec<&TradeExcursion> = rows.iter().filter(|r| r.net_profit > 0.0).collect();
    let losers: Vec<&TradeExcursion> = rows.iter().filter(|r| r.net_profit <= 0.0).collect();

    let w_mae: Vec<f64> = winners.iter().map(|r| r.mae_pct).collect();
    let w_mfe: Vec<f64> = winners.iter().map(|r| r.mfe_pct).collect();
    let l_mfe: Vec<f64> = losers.iter().map(|r| r.mfe_pct).collect();
    let w_eff: Vec<f64> = winners.iter().map(|r| r.exit_efficiency).collect();

    let avg_mae = mean(&all_mae);
    let avg_mfe = mean(&all_mfe);
    let edge_ratio = if avg_mae > 1e-9 {
        avg_mfe / avg_mae
    } else if avg_mfe > 0.0 {
        10.0
    } else {
        0.0
    };

    ExcursionSummary {
        avg_mae_pct: avg_mae,
        avg_mfe_pct: avg_mfe,
        avg_win_mae_pct: mean(&w_mae),
        avg_loss_mfe_pct: mean(&l_mfe),
        edge_ratio,
        avg_exit_efficiency: mean(&w_eff),
        suggested_stop_mae_p90_pct: percentile(w_mae, 0.90),
        suggested_tp_mfe_p50_pct: percentile(w_mfe, 0.50),
        trades: rows,
    }
}

/// Run one Pine strategy across a basket of symbols with equal capital allocation,
/// returning combined portfolio equity stats, pairwise correlations, and excursion diagnostics.
pub fn run_portfolio(
    source: &str,
    series: &[SymbolSeries],
    base_cfg: &StrategyConfig,
    inputs: BTreeMap<String, JsonValue>,
    limits: &Limits,
) -> Result<PortfolioReport, String> {
    if series.is_empty() {
        return Err("portfolio test requires at least one symbol".into());
    }
    let total_cap = base_cfg.initial_capital.max(1.0);
    let per_sym_cap = total_cap / series.len() as f64;

    let mut symbols_out = Vec::with_capacity(series.len());
    let mut daily_maps: Vec<(String, BTreeMap<i64, f64>)> = Vec::with_capacity(series.len());
    let mut all_excursions = Vec::new();
    let mut sum_individual_dd = 0.0f64;

    for s in series {
        let mut cfg = base_cfg.clone();
        cfg.initial_capital = per_sym_cap;
        if let Some(sp) = s.spread {
            cfg.spread = sp;
        }
        if let Some(pv) = s.point_value {
            cfg.point_value = pv;
        }

        let req = BacktestRequest {
            source: source.to_string(),
            inputs: inputs.clone(),
            symbol: s.symbol.clone(),
            tf: if s.tf.is_empty() {
                "M15".into()
            } else {
                s.tf.clone()
            },
            bars: s.bars.clone(),
            config: Some(cfg),
            ..Default::default()
        };
        let out = backtest(&req, limits);
        if let Some(err) = out.chart.error {
            return Err(format!("{}: {err}", s.symbol));
        }
        let rep: StrategyReport = out.report.unwrap_or_default();
        sum_individual_dd += rep.max_drawdown_pct;
        symbols_out.push(PortfolioSymbolResult {
            symbol: s.symbol.clone(),
            net_profit: rep.net_profit,
            net_profit_pct: rep.return_pct,
            trades: rep.total_trades,
            win_rate_pct: rep.win_rate_pct,
            profit_factor: rep.profit_factor,
            max_drawdown_pct: rep.max_drawdown_pct,
            sharpe: rep.sharpe_daily,
        });
        let exc = compute_excursions(&s.symbol, &s.bars, &rep.trades);
        all_excursions.extend(exc.trades);

        let mut day_pnl: BTreeMap<i64, f64> = BTreeMap::new();
        for pt in &rep.equity_curve {
            day_pnl.insert(pt.time.div_euclid(86_400), pt.equity - per_sym_cap);
        }
        daily_maps.push((s.symbol.clone(), day_pnl));
    }

    let mut all_days: Vec<i64> = daily_maps
        .iter()
        .flat_map(|(_, m)| m.keys().copied())
        .collect();
    all_days.sort_unstable();
    all_days.dedup();

    let mut peak = total_cap;
    let mut max_dd_pct = 0.0f64;
    let mut eq_series = Vec::with_capacity(all_days.len());
    let mut last_pnl = vec![0.0f64; daily_maps.len()];
    for &d in &all_days {
        let mut sum_pnl = 0.0;
        for (i, (_, m)) in daily_maps.iter().enumerate() {
            if let Some(&v) = m.get(&d) {
                last_pnl[i] = v;
            }
            sum_pnl += last_pnl[i];
        }
        let eq = total_cap + sum_pnl;
        peak = peak.max(eq);
        if peak > 0.0 {
            max_dd_pct = max_dd_pct.max((peak - eq) / peak * 100.0);
        }
        eq_series.push(eq);
    }

    let final_equity = eq_series.last().copied().unwrap_or(total_cap);
    let total_net_profit = final_equity - total_cap;
    let total_net_profit_pct = total_net_profit / total_cap * 100.0;
    let daily_rets: Vec<f64> = eq_series
        .windows(2)
        .filter_map(|w| {
            if w[0] > 0.0 {
                Some((w[1] - w[0]) / w[0])
            } else {
                None
            }
        })
        .collect();
    let portfolio_sharpe = if daily_rets.len() >= 2 {
        let n = daily_rets.len() as f64;
        let m = daily_rets.iter().sum::<f64>() / n;
        let sd = (daily_rets.iter().map(|r| (r - m).powi(2)).sum::<f64>() / (n - 1.0)).sqrt();
        if sd > 0.0 {
            m / sd * 252.0f64.sqrt()
        } else {
            0.0
        }
    } else {
        0.0
    };

    let mut correlations = Vec::new();
    for i in 0..daily_maps.len() {
        for j in (i + 1)..daily_maps.len() {
            correlations.push(PortfolioCorrelation {
                symbol_a: daily_maps[i].0.clone(),
                symbol_b: daily_maps[j].0.clone(),
                correlation: daily_correlation(&daily_maps[i].1, &daily_maps[j].1),
            });
        }
    }

    let avg_ind_dd = sum_individual_dd / series.len() as f64;
    let diversification_ratio = if max_dd_pct > 1e-6 {
        (avg_ind_dd / max_dd_pct).max(0.0)
    } else {
        1.0
    };

    Ok(PortfolioReport {
        symbols: symbols_out,
        correlations,
        total_net_profit,
        total_net_profit_pct,
        portfolio_max_dd_pct: max_dd_pct,
        portfolio_sharpe,
        diversification_ratio,
        excursions: summarize_excursions(all_excursions),
    })
}

/// Rolling multi-window Walk-Forward Consistency check across `num_folds` sequential IS/OOS splits.
pub fn rolling_walk_forward(
    source: &str,
    symbol: &str,
    tf: &str,
    bars: &[Bar],
    base_cfg: &StrategyConfig,
    inputs: BTreeMap<String, JsonValue>,
    num_folds: usize,
    limits: &Limits,
) -> Result<RollingWalkForwardReport, String> {
    let k = num_folds.clamp(2, 10);
    if bars.len() < k * 40 {
        return Err(format!(
            "need at least {} bars for {k}-window walk-forward",
            k * 40
        ));
    }
    let step = bars.len() / (k + 1);
    let mut windows = Vec::with_capacity(k);
    let mut is_sum = 0.0;
    let mut oos_sum = 0.0;
    let mut oos_sharpe_sum = 0.0;
    let mut oos_pf_sum = 0.0;

    for f in 0..k {
        let is_start = f * step;
        let is_end = ((f + 1) * step + step / 2).min(bars.len().saturating_sub(step / 2));
        let oos_start = is_end;
        let oos_end = (oos_start + step).min(bars.len());
        if oos_end <= oos_start + 10 {
            break;
        }

        let is_req = BacktestRequest {
            source: source.to_string(),
            inputs: inputs.clone(),
            symbol: symbol.to_string(),
            tf: tf.to_string(),
            bars: bars[is_start..is_end].to_vec(),
            config: Some(base_cfg.clone()),
            ..Default::default()
        };
        let oos_req = BacktestRequest {
            source: source.to_string(),
            inputs: inputs.clone(),
            symbol: symbol.to_string(),
            tf: tf.to_string(),
            bars: bars[oos_start..oos_end].to_vec(),
            config: Some(base_cfg.clone()),
            ..Default::default()
        };

        let is_out = backtest(&is_req, limits);
        if let Some(err) = is_out.chart.error {
            return Err(err.to_string());
        }
        let oos_out = backtest(&oos_req, limits);
        if let Some(err) = oos_out.chart.error {
            return Err(err.to_string());
        }

        let is_rep = is_out.report.unwrap_or_default();
        let oos_rep = oos_out.report.unwrap_or_default();
        let passed =
            oos_rep.return_pct > 0.0 && oos_rep.profit_factor >= 1.05 && oos_rep.total_trades >= 2;
        is_sum += is_rep.return_pct;
        oos_sum += oos_rep.return_pct;
        oos_sharpe_sum += oos_rep.sharpe_daily;
        oos_pf_sum += oos_rep.profit_factor;

        windows.push(WalkForwardWindow {
            fold: f + 1,
            is_bars: is_end - is_start,
            oos_bars: oos_end - oos_start,
            is_return_pct: is_rep.return_pct,
            oos_return_pct: oos_rep.return_pct,
            is_sharpe: is_rep.sharpe_daily,
            oos_sharpe: oos_rep.sharpe_daily,
            oos_profit_factor: oos_rep.profit_factor,
            oos_trades: oos_rep.total_trades,
            passed,
        });
    }

    let total_windows = windows.len();
    let passed_windows = windows.iter().filter(|w| w.passed).count();
    let stability_score_pct = if total_windows > 0 {
        passed_windows as f64 * 100.0 / total_windows as f64
    } else {
        0.0
    };
    let avg_oos_sharpe = if total_windows > 0 {
        oos_sharpe_sum / total_windows as f64
    } else {
        0.0
    };
    let avg_oos_profit_factor = if total_windows > 0 {
        oos_pf_sum / total_windows as f64
    } else {
        0.0
    };
    let oos_degradation_ratio = if is_sum.abs() > 1e-6 {
        oos_sum / is_sum
    } else {
        0.0
    };
    let verdict = if stability_score_pct >= 60.0 && avg_oos_profit_factor >= 1.1 {
        "Consistent across unseen windows".into()
    } else if stability_score_pct >= 40.0 {
        "Mixed across unseen windows".into()
    } else {
        "Unstable on unseen data".into()
    };

    Ok(RollingWalkForwardReport {
        windows,
        passed_windows,
        total_windows,
        stability_score_pct,
        avg_oos_sharpe,
        avg_oos_profit_factor,
        oos_degradation_ratio,
        verdict,
    })
}

fn daily_correlation(a: &BTreeMap<i64, f64>, b: &BTreeMap<i64, f64>) -> f64 {
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut prev_a: Option<f64> = None;
    let mut prev_b: Option<f64> = None;
    for (&day, &va) in a {
        if let Some(&vb) = b.get(&day) {
            if let (Some(pa), Some(pb)) = (prev_a, prev_b) {
                xs.push(va - pa);
                ys.push(vb - pb);
            }
            prev_a = Some(va);
            prev_b = Some(vb);
        }
    }
    if xs.len() < 3 {
        return 0.0;
    }
    let n = xs.len() as f64;
    let mx = xs.iter().sum::<f64>() / n;
    let my = ys.iter().sum::<f64>() / n;
    let cov: f64 = xs.iter().zip(&ys).map(|(x, y)| (x - mx) * (y - my)).sum();
    let sx: f64 = xs.iter().map(|x| (x - mx).powi(2)).sum::<f64>().sqrt();
    let sy: f64 = ys.iter().map(|y| (y - my).powi(2)).sum::<f64>().sqrt();
    if sx > 1e-12 && sy > 1e-12 {
        (cov / (sx * sy)).clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_bars(n: usize, start_price: f64, phase: f64) -> Vec<Bar> {
        let mut bars = Vec::with_capacity(n);
        let mut px = start_price;
        for i in 0..n {
            let drift = ((i as f64 * 0.14 + phase).sin()) * 2.4 + 0.12;
            let open = px;
            let close = (px + drift).max(10.0);
            let high = open.max(close) + 1.2;
            let low = (open.min(close) - 1.0).max(5.0);
            bars.push(Bar {
                time: 1_700_000_000 + (i as i64) * 3600,
                open,
                high,
                low,
                close,
                volume: 100.0,
            });
            px = close;
        }
        bars
    }

    #[test]
    fn excursion_metrics_compute_mae_mfe_and_capture() {
        let bars = vec![
            Bar {
                time: 1,
                open: 100.0,
                high: 101.0,
                low: 99.0,
                close: 100.0,
                volume: 10.0,
            },
            Bar {
                time: 2,
                open: 100.0,
                high: 106.0,
                low: 98.0,
                close: 104.0,
                volume: 10.0,
            },
            Bar {
                time: 3,
                open: 104.0,
                high: 105.0,
                low: 102.0,
                close: 103.0,
                volume: 10.0,
            },
        ];
        let trade = ClosedTrade {
            entry_id: "L".into(),
            exit_id: "X".into(),
            direction: Direction::Long,
            qty: 1.0,
            entry_bar: 0,
            exit_bar: 2,
            entry_time: 1,
            exit_time: 3,
            entry_price: 100.0,
            exit_price: 103.0,
            gross_profit: 3.0,
            commission: 0.0,
            swap: 0.0,
            net_profit: 3.0,
            return_pct: 3.0,
            mae: 2.0,
            mfe: 6.0,
            entry_comment: String::new(),
            exit_comment: String::new(),
        };
        let sum = compute_excursions("XAUUSD", &bars, &[trade]);
        assert!((sum.avg_mae_pct - 2.0).abs() < 1e-6);
        assert!((sum.avg_mfe_pct - 6.0).abs() < 1e-6);
        assert!((sum.edge_ratio - 3.0).abs() < 1e-6);
        assert!((sum.avg_exit_efficiency - 0.5).abs() < 1e-6);
    }

    #[test]
    fn portfolio_and_rolling_walk_forward_run_end_to_end() {
        let src = r#"//@version=5
strategy("Test Cross", overlay=true, initial_capital=10000)
f = ta.ema(close, 5)
s = ta.ema(close, 15)
if ta.crossover(f, s)
    strategy.entry("L", strategy.long)
if ta.crossunder(f, s)
    strategy.entry("S", strategy.short)
"#;
        let b1 = synthetic_bars(240, 2000.0, 0.0);
        let b2 = synthetic_bars(240, 100.0, 1.4);
        let cfg = StrategyConfig::default();
        let limits = Limits::default();

        let port = run_portfolio(
            src,
            &[
                SymbolSeries {
                    symbol: "XAUUSD".into(),
                    tf: "H1".into(),
                    bars: b1.clone(),
                    spread: None,
                    point_value: None,
                },
                SymbolSeries {
                    symbol: "EURUSD".into(),
                    tf: "H1".into(),
                    bars: b2,
                    spread: None,
                    point_value: None,
                },
            ],
            &cfg,
            BTreeMap::new(),
            &limits,
        )
        .expect("portfolio run");
        assert_eq!(port.symbols.len(), 2);
        assert_eq!(port.correlations.len(), 1);

        let wf = rolling_walk_forward(src, "XAUUSD", "H1", &b1, &cfg, BTreeMap::new(), 3, &limits)
            .expect("walk-forward run");
        assert_eq!(wf.total_windows, 3);
    }
}
