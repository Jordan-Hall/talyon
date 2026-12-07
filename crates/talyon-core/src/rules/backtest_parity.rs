//! B8 broker-deal reconciliation and B11 cross-path replay parity.
//!
//! Two checks that keep backtesting honest:
//! - **B8 (proof against the broker):** pairs closed broker positions (rebuilt
//!   from `Deal` records) with the nearest backtest trade of the same symbol
//!   and side within a time window, reporting entry, exit and P/L deltas plus
//!   broker-only and backtest-only trades.
//! - **B11 (replay parity):** tests running identical tick data through the
//!   real-tick path, M1-bar path and whole-candle path so fill ordering and
//!   stop/target precedence stay aligned.

use crate::model::{Deal, DealEntry, Side};
use crate::rules::strategy::BacktestTrade;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A reconstructed closed broker position from raw MT5 deals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrokerTrade {
    pub position_id: i64,
    pub symbol: String,
    pub side: Side,
    pub entry_time: i64,
    pub exit_time: i64,
    pub entry_price: f64,
    pub exit_price: f64,
    pub volume: f64,
    pub net_pnl: f64,
    pub comment: String,
}

/// One matched pair of a real broker trade and its nearest backtest trade.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParityMatch {
    pub position_id: i64,
    pub symbol: String,
    pub side: Side,
    pub broker_entry_time: i64,
    pub backtest_entry_time: i64,
    pub entry_time_delta_secs: i64,
    pub entry_price_delta: f64,
    pub exit_price_delta: f64,
    pub pnl_delta: f64,
}

/// Summary of broker deals versus backtest trades (B8).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ParityReport {
    pub broker_trades: usize,
    pub backtest_trades: usize,
    pub matched: Vec<ParityMatch>,
    pub broker_only: usize,
    pub backtest_only: usize,
    pub mean_abs_entry_delta: f64,
    pub mean_abs_exit_delta: f64,
    pub total_pnl_delta: f64,
}

/// Reconstruct closed broker positions from raw `Deal` entries (`In` + `Out`).
pub fn broker_trades_from_deals(deals: &[Deal]) -> Vec<BrokerTrade> {
    #[derive(Default)]
    struct Acc {
        symbol: String,
        side: Option<Side>,
        entry_time: i64,
        exit_time: i64,
        in_vol: f64,
        out_vol: f64,
        in_notional: f64,
        out_notional: f64,
        net_pnl: f64,
        comment: String,
    }
    let mut by_pos: BTreeMap<i64, Acc> = BTreeMap::new();
    let mut ordered: Vec<&Deal> = deals.iter().collect();
    ordered.sort_by_key(|d| (d.time, d.ticket));
    for d in ordered {
        if d.volume <= 0.0 || !d.price.is_finite() {
            continue;
        }
        let a = by_pos.entry(d.position_id).or_default();
        if a.symbol.is_empty() {
            a.symbol = d.symbol.clone();
        }
        a.net_pnl += d.net();
        match d.entry {
            DealEntry::In => {
                if a.side.is_none() {
                    a.side = Some(d.side);
                    a.entry_time = d.time;
                    a.comment = d.comment.clone();
                }
                a.in_vol += d.volume;
                a.in_notional += d.price * d.volume;
            }
            DealEntry::Out => {
                a.exit_time = a.exit_time.max(d.time);
                a.out_vol += d.volume;
                a.out_notional += d.price * d.volume;
            }
            DealEntry::InOut => {}
        }
    }
    by_pos
        .into_iter()
        .filter_map(|(position_id, a)| {
            let side = a.side?;
            if a.in_vol <= 0.0 || (a.in_vol - a.out_vol).abs() > 1e-6 {
                return None;
            }
            Some(BrokerTrade {
                position_id,
                symbol: a.symbol,
                side,
                entry_time: a.entry_time,
                exit_time: a.exit_time,
                entry_price: a.in_notional / a.in_vol,
                exit_price: a.out_notional / a.out_vol,
                volume: a.in_vol,
                net_pnl: a.net_pnl,
                comment: a.comment,
            })
        })
        .collect()
}

/// Pair each closed broker trade with the nearest unmatched backtest trade
/// (same side, entry within `window_secs`) and summarise the deltas (B8).
pub fn reconcile_deals_with_backtest(
    deals: &[Deal],
    symbol: &str,
    backtest: &[BacktestTrade],
    window_secs: i64,
) -> ParityReport {
    let broker: Vec<BrokerTrade> = broker_trades_from_deals(deals)
        .into_iter()
        .filter(|t| t.symbol.eq_ignore_ascii_case(symbol))
        .collect();
    let mut used = vec![false; backtest.len()];
    let mut matched = Vec::new();
    for b in &broker {
        let mut best: Option<(usize, i64)> = None;
        for (idx, bt) in backtest.iter().enumerate() {
            if used[idx] || bt.side != b.side {
                continue;
            }
            let bt_entry_time = if bt.entry_time > 0 {
                bt.entry_time
            } else {
                bt.time
            };
            let dt = (bt_entry_time - b.entry_time).abs();
            if dt <= window_secs && best.map_or(true, |(_, d)| dt < d) {
                best = Some((idx, dt));
            }
        }
        if let Some((idx, _)) = best {
            used[idx] = true;
            let bt = &backtest[idx];
            let bt_entry_time = if bt.entry_time > 0 {
                bt.entry_time
            } else {
                bt.time
            };
            matched.push(ParityMatch {
                position_id: b.position_id,
                symbol: b.symbol.clone(),
                side: b.side,
                broker_entry_time: b.entry_time,
                backtest_entry_time: bt_entry_time,
                entry_time_delta_secs: bt_entry_time - b.entry_time,
                entry_price_delta: bt.entry - b.entry_price,
                exit_price_delta: bt.exit - b.exit_price,
                pnl_delta: bt.profit - b.net_pnl,
            });
        }
    }
    let m = matched.len();
    let mean_abs_entry_delta = if m > 0 {
        matched
            .iter()
            .map(|x| x.entry_price_delta.abs())
            .sum::<f64>()
            / m as f64
    } else {
        0.0
    };
    let mean_abs_exit_delta = if m > 0 {
        matched
            .iter()
            .map(|x| x.exit_price_delta.abs())
            .sum::<f64>()
            / m as f64
    } else {
        0.0
    };
    let total_pnl_delta = matched.iter().map(|x| x.pnl_delta).sum::<f64>();
    ParityReport {
        broker_trades: broker.len(),
        backtest_trades: backtest.len(),
        broker_only: broker.len().saturating_sub(m),
        backtest_only: backtest.len().saturating_sub(m),
        matched,
        mean_abs_entry_delta,
        mean_abs_exit_delta,
        total_pnl_delta,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markup::{self, config::MarkupConfig, ranker::Ranker};
    use crate::model::{Bar, SymbolSpec};
    use crate::rules::strategy::{BacktestOptions, backtest_with};
    use crate::rules::ticks::{MemoryTicks, Tick};

    #[test]
    fn b8_reconciles_broker_deals_with_backtest_trades() {
        let deals = vec![
            Deal {
                ticket: 1,
                order: 1,
                position_id: 100,
                symbol: "XAUUSD".into(),
                side: Side::Buy,
                entry: DealEntry::In,
                volume: 0.1,
                price: 2500.20,
                profit: 0.0,
                swap: 0.0,
                commission: -0.35,
                time: 1_700_000_000,
                comment: "st:s1#abc".into(),
            },
            Deal {
                ticket: 2,
                order: 2,
                position_id: 100,
                symbol: "XAUUSD".into(),
                side: Side::Sell,
                entry: DealEntry::Out,
                volume: 0.1,
                price: 2510.20,
                profit: 100.0,
                swap: 0.0,
                commission: -0.35,
                time: 1_700_003_600,
                comment: "st:s1#abc".into(),
            },
        ];
        let bt = vec![BacktestTrade {
            time: 1_700_003_600,
            entry_time: 1_700_000_060,
            exit_time: 1_700_003_600,
            side: Side::Buy,
            entry: 2500.00,
            stop: 2495.00,
            target: 2510.00,
            exit: 2510.00,
            r: 2.0,
            reason: "tp".into(),
            outcome: "win".into(),
            mae_r: -0.1,
            mfe_r: 2.0,
            lots: 0.1,
            profit: 100.0,
            strategy: "s1".into(),
            risk: 5.0,
        }];
        let rep = reconcile_deals_with_backtest(&deals, "XAUUSD", &bt, 3600);
        assert_eq!(rep.broker_trades, 1);
        assert_eq!(rep.backtest_trades, 1);
        assert_eq!(rep.matched.len(), 1);
        assert_eq!(rep.broker_only, 0);
        assert_eq!(rep.backtest_only, 0);
        assert!((rep.mean_abs_entry_delta - 0.20).abs() < 1e-6);
        assert!((rep.mean_abs_exit_delta - 0.20).abs() < 1e-6);
        assert!((rep.total_pnl_delta - 0.70).abs() < 1e-6);
    }

    #[test]
    fn b11_tick_m1_and_candle_replays_agree_on_clean_trend_breakout() {
        let base_t = 1_700_000_000_i64;
        let mut h1 = Vec::new();
        let mut m1 = Vec::new();
        let mut ticks = Vec::new();
        for i in 0..80_i64 {
            let t = base_t + i * 3600;
            let (o, h, l, c) = if i < 65 {
                let p = 2000.0 + ((i % 4) as f64) * 1.0;
                (p, p + 2.0, p - 2.0, p + 0.5)
            } else if i == 65 {
                (2005.0, 2022.0, 2004.0, 2020.0)
            } else if i == 66 {
                (2020.0, 2080.0, 2019.0, 2075.0)
            } else {
                (2075.0, 2078.0, 2073.0, 2076.0)
            };
            h1.push(Bar {
                time: t,
                open: o,
                high: h,
                low: l,
                close: c,
                volume: 100.0,
            });
            for m in 0..60_i64 {
                let mt = t + m * 60;
                let frac = m as f64 / 59.0;
                let p = o + (c - o) * frac;
                let mh = if m == 30 { h } else { p + 0.2 };
                let ml = if m == 15 { l } else { p - 0.2 };
                m1.push(Bar {
                    time: mt,
                    open: p,
                    high: mh,
                    low: ml,
                    close: p,
                    volume: 2.0,
                });
                ticks.push(Tick {
                    time_ms: mt * 1000,
                    bid: p,
                    ask: p + 0.20,
                });
                if m == 30 {
                    ticks.push(Tick {
                        time_ms: mt * 1000 + 500,
                        bid: h,
                        ask: h + 0.20,
                    });
                }
            }
        }
        let mut st =
            crate::rules::library::strategy_on("lib_turtle_breakout", "XAUUSD", "H1", "parity")
                .expect("lib_turtle_breakout exists");
        st.session.start_minute = 0;
        st.session.end_minute = 0;
        st.session.days = [true; 7];
        st.session.uk_hours = None;
        let spec = SymbolSpec::xauusd();
        let cfg = MarkupConfig::default();
        let ranker = Ranker::default_weights();
        let compute_markup = |w: &[Bar]| markup::compute("XAUUSD", "H1", w, &spec, &cfg, &ranker);
        let res_bars = backtest_with(
            &st,
            "XAUUSD",
            "H1",
            &h1,
            &spec,
            compute_markup,
            0,
            60,
            &BacktestOptions::default(),
        );
        let opts_m1 = BacktestOptions {
            m1: Some(&m1),
            ..Default::default()
        };
        let res_m1 = backtest_with(
            &st,
            "XAUUSD",
            "H1",
            &h1,
            &spec,
            compute_markup,
            0,
            60,
            &opts_m1,
        );
        let mem = MemoryTicks {
            ticks,
            from: base_t,
            to: base_t + 80 * 3600,
        };
        let opts_ticks = BacktestOptions {
            m1: Some(&m1),
            ticks: Some(&mem),
            ..Default::default()
        };
        let res_ticks = backtest_with(
            &st,
            "XAUUSD",
            "H1",
            &h1,
            &spec,
            compute_markup,
            0,
            60,
            &opts_ticks,
        );
        assert!(
            res_bars.trades >= 1 && res_m1.trades >= 1 && res_ticks.trades >= 1,
            "trades: bars={} m1={} ticks={}",
            res_bars.trades,
            res_m1.trades,
            res_ticks.trades
        );
        assert_eq!(res_bars.sample[0].side, res_m1.sample[0].side);
        assert_eq!(res_m1.sample[0].side, res_ticks.sample[0].side);
    }

    #[test]
    fn shared_chart_axis_fixture_matches_rust_nice_step_rule() {
        let raw = include_str!("../../../../fixtures/chart_axis_cases.json");
        let v: serde_json::Value = serde_json::from_str(raw).unwrap();
        let cases = v["cases"].as_array().unwrap();
        assert!(!cases.is_empty());
        let nice_step = |range: f64, target: i64| -> f64 {
            let raw = range / (target.max(1) as f64);
            let mag = 10.0_f64.powf(raw.log10().floor());
            let norm = raw / mag;
            let nice = if norm <= 1.0 {
                1.0
            } else if norm <= 1.5 {
                1.5
            } else if norm <= 2.0 {
                2.0
            } else if norm <= 2.5 {
                2.5
            } else if norm <= 3.0 {
                3.0
            } else if norm <= 4.0 {
                4.0
            } else if norm <= 5.0 {
                5.0
            } else if norm <= 6.0 {
                6.0
            } else if norm <= 8.0 {
                8.0
            } else {
                10.0
            };
            nice * mag
        };
        for c in cases {
            let min = c["min"].as_f64().unwrap();
            let max = c["max"].as_f64().unwrap();
            let max_labels = c["maxLabels"].as_i64().unwrap();
            let expected = c["expectedStep"].as_f64().unwrap();
            let got = nice_step(max - min, max_labels);
            assert!(
                (got - expected).abs() < 1e-9,
                "case {}: got {got}, expected {expected}",
                c["symbol"]
            );
        }
    }
}
