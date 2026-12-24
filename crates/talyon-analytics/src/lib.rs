//! Pure trade journal analytics & multi-timeframe synced bar replay:
//! - Exact MAE / MFE excursion analysis against historical candles
//! - Session × Weekday & UTC-hour performance heatmaps (with losing-hour detection)
//! - Multi-timeframe synced Bar Replay with zero look-ahead leakage

pub mod research_gate;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use talyon_propguard::{AccountHealth, PropRuleSet};
use talyon_studies::Bar;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClosedTradeInput {
    pub id: String,
    pub symbol: String,
    pub is_buy: bool,
    pub open_time: i64,
    pub close_time: i64,
    pub entry: f64,
    pub exit: f64,
    pub initial_sl: f64,
    pub volume: f64,
    pub net_pnl: f64,
    pub pip_size: f64,
    #[serde(default)]
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExcursionRow {
    pub trade_id: String,
    /// Worst drawdown reached while open (always >= 0, in pips).
    pub mae_pips: f64,
    /// Best unrealized run-up reached while open (always >= 0, in pips).
    pub mfe_pips: f64,
    pub mae_r: f64,
    pub mfe_r: f64,
    pub realized_r: f64,
    /// Portion of peak MFE captured at exit (0..100%).
    pub capture_pct: f64,
    /// Pips left on the table between peak MFE and exit.
    pub left_on_table_pips: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExcursionSummary {
    pub rows: Vec<ExcursionRow>,
    pub avg_mae_r: f64,
    pub avg_mfe_r: f64,
    pub avg_capture_pct: f64,
    pub winners_avg_left_pips: f64,
}

/// Compute exact MAE / MFE for every closed trade using historical candles.
pub fn compute_excursions(
    trades: &[ClosedTradeInput],
    bars_by_symbol: &BTreeMap<String, Vec<Bar>>,
) -> ExcursionSummary {
    let mut rows = Vec::with_capacity(trades.len());
    for t in trades {
        let pip = t.pip_size.max(1e-6);
        let sign = if t.is_buy { 1.0 } else { -1.0 };
        let risk = if t.initial_sl > 0.0 {
            (t.entry - t.initial_sl).abs()
        } else {
            0.0
        };
        let mut worst_px = t.entry.min(t.exit);
        let mut best_px = t.entry.max(t.exit);
        if !t.is_buy {
            std::mem::swap(&mut worst_px, &mut best_px);
        }

        if let Some(bars) = bars_by_symbol.get(&t.symbol) {
            for b in bars
                .iter()
                .filter(|b| b.time >= t.open_time && b.time <= t.close_time)
            {
                if t.is_buy {
                    if b.low < worst_px {
                        worst_px = b.low;
                    }
                    if b.high > best_px {
                        best_px = b.high;
                    }
                } else {
                    if b.high > worst_px {
                        worst_px = b.high;
                    }
                    if b.low < best_px {
                        best_px = b.low;
                    }
                }
            }
        }
        let mae_price = ((t.entry - worst_px) * sign).max(0.0);
        let mfe_price = ((best_px - t.entry) * sign).max(0.0);
        let realized_price = (t.exit - t.entry) * sign;
        let mae_pips = mae_price / pip;
        let mfe_pips = mfe_price / pip;
        let realized_pips = realized_price / pip;
        let mae_r = if risk > 1e-9 { mae_price / risk } else { 0.0 };
        let mfe_r = if risk > 1e-9 { mfe_price / risk } else { 0.0 };
        let realized_r = if risk > 1e-9 {
            realized_price / risk
        } else {
            0.0
        };
        let capture_pct = if mfe_pips > 1e-6 {
            (realized_pips / mfe_pips * 100.0).clamp(-100.0, 100.0)
        } else {
            0.0
        };
        let left_on_table_pips = (mfe_pips - realized_pips.max(0.0)).max(0.0);

        rows.push(ExcursionRow {
            trade_id: t.id.clone(),
            mae_pips,
            mfe_pips,
            mae_r,
            mfe_r,
            realized_r,
            capture_pct,
            left_on_table_pips,
        });
    }
    let n = rows.len().max(1) as f64;
    let winners: Vec<&ExcursionRow> = rows
        .iter()
        .filter(|r| r.realized_r > 0.0 || r.capture_pct > 0.0)
        .collect();
    ExcursionSummary {
        avg_mae_r: rows.iter().map(|r| r.mae_r).sum::<f64>() / n,
        avg_mfe_r: rows.iter().map(|r| r.mfe_r).sum::<f64>() / n,
        avg_capture_pct: rows.iter().map(|r| r.capture_pct).sum::<f64>() / n,
        winners_avg_left_pips: if winners.is_empty() {
            0.0
        } else {
            winners.iter().map(|r| r.left_on_table_pips).sum::<f64>() / winners.len() as f64
        },
        rows,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BucketStats {
    pub key: String,
    pub trades: usize,
    pub wins: usize,
    pub win_rate_pct: f64,
    pub net_pnl: f64,
    pub profit_factor: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PerformanceHeatmap {
    pub by_session: Vec<BucketStats>,
    pub by_weekday: Vec<BucketStats>,
    pub by_utc_hour: Vec<BucketStats>,
    /// UTC hours with >= 3 trades, net negative P&L, and < 40% win rate (candidates for 1-tap lockout).
    pub losing_utc_hours: Vec<u8>,
}

fn session_of(hour: u8) -> &'static str {
    match hour {
        0..=6 => "Asian",
        7..=11 => "London",
        12..=16 => "NY AM",
        17..=20 => "NY PM",
        _ => "Rollover",
    }
}

fn weekday_name(ts: i64) -> &'static str {
    // 1970-01-01 was Thursday (4)
    match (ts.div_euclid(86_400) + 4).rem_euclid(7) {
        0 => "Sun",
        1 => "Mon",
        2 => "Tue",
        3 => "Wed",
        4 => "Thu",
        5 => "Fri",
        _ => "Sat",
    }
}

fn summarize(map: BTreeMap<String, Vec<f64>>) -> Vec<BucketStats> {
    map.into_iter()
        .map(|(key, pnls)| {
            let trades = pnls.len();
            let wins = pnls.iter().filter(|&&p| p > 0.0).count();
            let gross_win: f64 = pnls.iter().filter(|&&p| p > 0.0).sum();
            let gross_loss: f64 = pnls.iter().filter(|&&p| p < 0.0).map(|p| -p).sum();
            let pf = if gross_loss > 1e-9 {
                gross_win / gross_loss
            } else if gross_win > 0.0 {
                99.0
            } else {
                0.0
            };
            BucketStats {
                key,
                trades,
                wins,
                win_rate_pct: if trades > 0 {
                    wins as f64 / trades as f64 * 100.0
                } else {
                    0.0
                },
                net_pnl: pnls.iter().sum(),
                profit_factor: pf,
            }
        })
        .collect()
}

pub fn build_heatmap(trades: &[ClosedTradeInput]) -> PerformanceHeatmap {
    let mut sess: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut day: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut hr: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut hr_num: BTreeMap<u8, Vec<f64>> = BTreeMap::new();
    for t in trades {
        let hour = (t.open_time.rem_euclid(86_400) / 3600) as u8;
        sess.entry(session_of(hour).into())
            .or_default()
            .push(t.net_pnl);
        day.entry(weekday_name(t.open_time).into())
            .or_default()
            .push(t.net_pnl);
        hr.entry(format!("{hour:02}:00"))
            .or_default()
            .push(t.net_pnl);
        hr_num.entry(hour).or_default().push(t.net_pnl);
    }
    let losing_utc_hours = hr_num
        .into_iter()
        .filter(|(_, pnls)| {
            let n = pnls.len();
            let wins = pnls.iter().filter(|&&p| p > 0.0).count();
            let net: f64 = pnls.iter().sum();
            n >= 3 && net < 0.0 && (wins as f64 / n as f64) < 0.40
        })
        .map(|(h, _)| h)
        .collect();
    PerformanceHeatmap {
        by_session: summarize(sess),
        by_weekday: summarize(day),
        by_utc_hour: summarize(hr),
        losing_utc_hours,
    }
}

/// Zero-lookahead higher-timeframe synthesis up to `cursor_time`: aggregates
/// base bars (e.g. M1/M5) into forming higher-timeframe bars (e.g. H1/H4) so
/// Multi-Timeframe Bar Replay NEVER leaks future high/low/close values.
pub fn synced_htf_bars(base_bars: &[Bar], cursor_time: i64, htf_seconds: i64) -> Vec<Bar> {
    if htf_seconds <= 0 {
        return Vec::new();
    }
    let mut out: Vec<Bar> = Vec::new();
    for b in base_bars {
        if b.time > cursor_time {
            break;
        }
        let bucket = b.time.div_euclid(htf_seconds) * htf_seconds;
        if let Some(last) = out.last_mut() {
            if last.time == bucket {
                last.high = last.high.max(b.high);
                last.low = last.low.min(b.low);
                last.close = b.close;
                last.volume += b.volume;
                continue;
            }
        }
        out.push(Bar {
            time: bucket,
            open: b.open,
            high: b.high,
            low: b.low,
            close: b.close,
            volume: b.volume,
        });
    }
    out
}

/// Evaluate a simulated replay equity state against a prop-firm challenge preset.
pub fn score_replay_challenge(
    rules: &PropRuleSet,
    start_balance: f64,
    equity: f64,
    hwm: f64,
    day_start: f64,
) -> talyon_propguard::GuardStatus {
    let mut r = rules.clone();
    if r.initial_balance <= 0.0 {
        r.initial_balance = start_balance;
    }
    talyon_propguard::evaluate_status(
        &r,
        &AccountHealth {
            balance: equity,
            equity,
            day_start_equity: day_start,
            high_water_mark: hwm,
            open_risk_cash: 0.0,
            utc_hour: 12,
            nearest_news_abs_secs: None,
            day_end_high: hwm,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synced_htf_replay_never_leaks_future_wicks() {
        let base = vec![
            Bar {
                time: 3600,
                open: 100.0,
                high: 102.0,
                low: 99.0,
                close: 101.0,
                volume: 10.0,
            },
            Bar {
                time: 3900,
                open: 101.0,
                high: 104.0,
                low: 100.0,
                close: 103.0,
                volume: 10.0,
            },
            Bar {
                time: 4200,
                open: 103.0,
                high: 150.0,
                low: 50.0,
                close: 140.0,
                volume: 10.0,
            },
        ];
        let at_3900 = synced_htf_bars(&base, 3900, 3600);
        assert_eq!(at_3900.len(), 1);
        assert_eq!(at_3900[0].high, 104.0);
        assert_eq!(at_3900[0].low, 99.0);
        assert_eq!(at_3900[0].close, 103.0);
    }

    #[test]
    fn excursion_computes_mae_mfe_and_capture_efficiency() {
        let mut map = BTreeMap::new();
        map.insert(
            "XAUUSD".into(),
            vec![
                Bar {
                    time: 100,
                    open: 3600.0,
                    high: 3602.0,
                    low: 3598.0,
                    close: 3601.0,
                    volume: 10.0,
                },
                Bar {
                    time: 200,
                    open: 3601.0,
                    high: 3610.0,
                    low: 3600.5,
                    close: 3605.0,
                    volume: 10.0,
                },
            ],
        );
        let trades = vec![ClosedTradeInput {
            id: "t1".into(),
            symbol: "XAUUSD".into(),
            is_buy: true,
            open_time: 100,
            close_time: 200,
            entry: 3600.0,
            exit: 3605.0,
            initial_sl: 3595.0,
            volume: 0.1,
            net_pnl: 50.0,
            pip_size: 0.1,
            source: "Manual".into(),
        }];
        let s = compute_excursions(&trades, &map);
        assert!((s.rows[0].mae_pips - 20.0).abs() < 1e-6);
        assert!((s.rows[0].mfe_pips - 100.0).abs() < 1e-6);
        assert!((s.rows[0].capture_pct - 50.0).abs() < 1e-6);
    }
}
