//! Multi-symbol Smart Money Technique (SMT) divergence research replay.
//!
//! Aligns two correlated markets (for example `NAS100` against `SPX500`, or
//! `EURUSD` against `GBPUSD`) by candle timestamp and replays divergences where
//! the primary market sweeps a recent swing high/low while the correlated peer
//! fails to confirm the break.

use crate::model::{Bar, Side};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SmtConfig {
    /// Swing lookback window in bars for comparing highs/lows.
    pub lookback: usize,
    /// Stop distance in ATR multiples beyond the sweep extreme.
    pub stop_atr: f64,
    /// Target in R multiples.
    pub target_r: f64,
    /// Spread cost in price units applied per round-trip trade.
    pub spread: f64,
    /// True when `peer` is negatively correlated with `primary`
    /// (for example `EURUSD` vs `DXY`/`USDCAD`/`USDJPY`, or `XAUUSD` vs `DXY`).
    #[serde(default)]
    pub inverted_peer: bool,
    /// Require a strict full-range engulfing candle (close beyond prior candle's
    /// full high/low, not just body) to confirm the SMT divergence.
    #[serde(default)]
    pub require_full_engulfing: bool,
    /// Use two-swing SMT invalidation stop: Swing Point 2 when primary made the
    /// sweep extreme, Swing Point 1 when primary was the stronger non-sweeping leg.
    #[serde(default)]
    pub two_swing_stop: bool,
    /// Require the SMT signal bar to touch an active same-direction higher-TF
    /// (4x bar size) Fair Value Gap (IRL).
    #[serde(default)]
    pub require_htf_irl: bool,
}

impl Default for SmtConfig {
    fn default() -> Self {
        Self {
            lookback: 20,
            stop_atr: 1.0,
            target_r: 2.0,
            spread: 0.0,
            inverted_peer: false,
            require_full_engulfing: false,
            two_swing_stop: false,
            require_htf_irl: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmtTrade {
    pub entry_time: i64,
    pub exit_time: i64,
    pub side: Side,
    pub entry: f64,
    pub stop: f64,
    pub target: f64,
    pub exit: f64,
    pub r: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SmtReport {
    pub primary_symbol: String,
    pub peer_symbol: String,
    pub aligned_bars: usize,
    pub trades: usize,
    pub wins: usize,
    pub total_r: f64,
    pub max_drawdown_r: f64,
    pub profit_factor: f64,
    pub sample: Vec<SmtTrade>,
}

fn atr14(bars: &[Bar], i: usize) -> f64 {
    let start = i.saturating_sub(13).max(1);
    let mut sum = 0.0;
    let mut count = 0;
    for k in start..=i {
        let prev_c = bars[k - 1].close;
        let tr = (bars[k].high - bars[k].low)
            .max((bars[k].high - prev_c).abs())
            .max((bars[k].low - prev_c).abs());
        sum += tr;
        count += 1;
    }
    if count > 0 { sum / count as f64 } else { 0.0 }
}

/// Replay multi-symbol SMT divergence on `primary` candles against `peer` candles.
/// Entries trigger on the next aligned bar's open (zero look-ahead), stops are
/// tested before targets on ambiguous bars, and spread is deducted in R.
pub fn replay_smt(
    primary_symbol: &str,
    peer_symbol: &str,
    primary: &[Bar],
    peer: &[Bar],
    cfg: SmtConfig,
) -> SmtReport {
    let peer_by_time: HashMap<i64, &Bar> = peer.iter().map(|c| (c.time, c)).collect();
    let aligned: Vec<(&Bar, &Bar)> = primary
        .iter()
        .filter_map(|p| peer_by_time.get(&p.time).map(|q| (p, *q)))
        .collect();
    let mut report = SmtReport {
        primary_symbol: primary_symbol.into(),
        peer_symbol: peer_symbol.into(),
        aligned_bars: aligned.len(),
        ..Default::default()
    };
    let lb = cfg.lookback.max(3);
    if aligned.len() <= lb + 2 {
        return report;
    }
    let p_bars: Vec<Bar> = aligned.iter().map(|(p, _)| (*p).clone()).collect();
    let step = p_bars
        .windows(2)
        .map(|w| w[1].time - w[0].time)
        .filter(|&d| d > 0)
        .min()
        .unwrap_or(3600);
    let mut open: Option<(Side, i64, f64, f64, f64, f64)> = None;
    let mut eq = 0.0_f64;
    let mut peak = 0.0_f64;
    let mut gross_win = 0.0_f64;
    let mut gross_loss = 0.0_f64;

    let is_full_engulfing = |idx: usize, side: Side| -> bool {
        if idx == 0 {
            return false;
        }
        let prev = &p_bars[idx - 1];
        let curr = &p_bars[idx];
        match side {
            Side::Buy => prev.close < prev.open && curr.close > curr.open && curr.close > prev.high,
            Side::Sell => prev.close > prev.open && curr.close < curr.open && curr.close < prev.low,
        }
    };

    let in_htf_irl = |idx: usize, side: Side| -> bool {
        let htf_sec = step * 4;
        let window_start = idx.saturating_sub(240);
        let mut htf: Vec<Bar> = Vec::new();
        for b in &p_bars[window_start..=idx] {
            let bucket = b.time.div_euclid(htf_sec) * htf_sec;
            match htf.last_mut() {
                Some(x) if x.time == bucket => {
                    x.high = x.high.max(b.high);
                    x.low = x.low.min(b.low);
                    x.close = b.close;
                    x.volume += b.volume;
                }
                _ => htf.push(Bar { time: bucket, ..*b }),
            }
        }
        // Drop the in-progress HTF candle so zero look-ahead is guaranteed.
        if htf.len() < 4 {
            return false;
        }
        htf.pop();
        let fvgs = crate::markup::gaps::gaps(&htf, htf_sec, 0.0, 0);
        let curr = &p_bars[idx];
        let want_bull = side == Side::Buy;
        fvgs.iter()
            .any(|g| g.bullish == want_bull && !g.inverted && curr.low <= g.hi && curr.high >= g.lo)
    };

    for i in lb..(aligned.len() - 1) {
        let (p, q) = aligned[i];
        // Check active trade exit on bar i.
        if let Some((side, entry_time, entry, stop, target, risk)) = open {
            let hit_stop = match side {
                Side::Buy => p.low <= stop,
                Side::Sell => p.high >= stop,
            };
            let hit_target = match side {
                Side::Buy => p.high >= target,
                Side::Sell => p.low <= target,
            };
            if hit_stop || hit_target {
                // Conservative: stop before target if both hit inside the same bar.
                let exit = if hit_stop { stop } else { target };
                let raw_r = match side {
                    Side::Buy => (exit - entry - cfg.spread) / risk,
                    Side::Sell => (entry - exit - cfg.spread) / risk,
                };
                report.trades += 1;
                if raw_r > 0.0 {
                    report.wins += 1;
                    gross_win += raw_r;
                } else {
                    gross_loss += -raw_r;
                }
                eq += raw_r;
                peak = peak.max(eq);
                report.max_drawdown_r = report.max_drawdown_r.max(peak - eq);
                report.sample.push(SmtTrade {
                    entry_time,
                    exit_time: p.time,
                    side,
                    entry,
                    stop,
                    target,
                    exit,
                    r: raw_r,
                });
                open = None;
            }
            continue;
        }
        // Detect SMT divergence across the lookback window [i-lb .. i).
        let p_prev_low = aligned[i - lb..i]
            .iter()
            .map(|(b, _)| b.low)
            .fold(f64::INFINITY, f64::min);
        let q_prev_low = aligned[i - lb..i]
            .iter()
            .map(|(_, b)| b.low)
            .fold(f64::INFINITY, f64::min);
        let p_prev_high = aligned[i - lb..i]
            .iter()
            .map(|(b, _)| b.high)
            .fold(f64::NEG_INFINITY, f64::max);
        let q_prev_high = aligned[i - lb..i]
            .iter()
            .map(|(_, b)| b.high)
            .fold(f64::NEG_INFINITY, f64::max);

        // Track whether primary itself swept (Swing Point 2) or held a stronger
        // higher-low / lower-high while the peer swept (Swing Point 1).
        let (bull_swept, bull_stronger, bear_swept, bear_stronger) = if !cfg.inverted_peer {
            let bs = p.low < p_prev_low && q.low > q_prev_low && p.close > p_prev_low;
            let bhl = cfg.two_swing_stop
                && q.low < q_prev_low
                && p.low > p_prev_low
                && q.close > q_prev_low
                && p.close > p.open;
            let ss = p.high > p_prev_high && q.high < q_prev_high && p.close < p_prev_high;
            let slh = cfg.two_swing_stop
                && q.high > q_prev_high
                && p.high < p_prev_high
                && q.close < q_prev_high
                && p.close < p.open;
            (bs, bhl, ss, slh)
        } else {
            // Negatively correlated peer (e.g., EURUSD vs DXY/USDJPY/USDCAD):
            // primary lower low vs peer failing to make higher high -> bullish SMT.
            let bs = p.low < p_prev_low && q.high < q_prev_high && p.close > p_prev_low;
            let bhl = cfg.two_swing_stop
                && q.high > q_prev_high
                && p.low > p_prev_low
                && q.close < q_prev_high
                && p.close > p.open;
            let ss = p.high > p_prev_high && q.low > q_prev_low && p.close < p_prev_high;
            let slh = cfg.two_swing_stop
                && q.low < q_prev_low
                && p.high < p_prev_high
                && q.close > q_prev_low
                && p.close < p.open;
            (bs, bhl, ss, slh)
        };

        let side_opt = if bull_swept || bull_stronger {
            Some((Side::Buy, bull_swept))
        } else if bear_swept || bear_stronger {
            Some((Side::Sell, bear_swept))
        } else {
            None
        };
        let Some((side, primary_swept)) = side_opt else {
            continue;
        };
        if cfg.require_htf_irl && !in_htf_irl(i, side) {
            continue;
        }
        // Optional strict full-range engulfing confirmation on bar i (or bar i+1).
        let sig_i = if cfg.require_full_engulfing {
            if is_full_engulfing(i, side) {
                i
            } else if i + 2 < aligned.len() && is_full_engulfing(i + 1, side) {
                i + 1
            } else {
                continue;
            }
        } else {
            i
        };
        let next = aligned[sig_i + 1].0;
        let atr = atr14(&p_bars, sig_i).max(1e-6);
        let pad = cfg.stop_atr * atr * 0.25;
        match side {
            Side::Buy => {
                let entry = next.open;
                let anchor = if cfg.two_swing_stop && !primary_swept {
                    p_prev_low.min(p.low)
                } else {
                    p.low.min(p_bars[sig_i].low)
                };
                let stop = anchor - pad;
                let risk = (entry - stop).max(atr * 0.25);
                let target = entry + risk * cfg.target_r;
                open = Some((Side::Buy, next.time, entry, entry - risk, target, risk));
            }
            Side::Sell => {
                let entry = next.open;
                let anchor = if cfg.two_swing_stop && !primary_swept {
                    p_prev_high.max(p.high)
                } else {
                    p.high.max(p_bars[sig_i].high)
                };
                let stop = anchor + pad;
                let risk = (stop - entry).max(atr * 0.25);
                let target = entry - risk * cfg.target_r;
                open = Some((Side::Sell, next.time, entry, entry + risk, target, risk));
            }
        }
    }
    report.total_r = eq;
    report.profit_factor = if gross_loss > 0.0 {
        gross_win / gross_loss
    } else if gross_win > 0.0 {
        99.0
    } else {
        0.0
    };
    report
}

/// Live / single-bar closed-candle evaluator for multi-symbol SMT divergence.
/// Shares the exact zero-look-ahead logic of [`replay_smt`]: checks whether
/// the latest closed bar of `primary` (aligned by timestamp with `peer`)
/// completes an SMT divergence (and optional full-range engulfing + 4x HTF IRL).
pub fn smt_signal(
    primary: &[Bar],
    peer: &[Bar],
    peer_symbol: &str,
    cfg: SmtConfig,
) -> Option<crate::rules::strategy::Signal> {
    let last_p = primary.last()?;
    let lb = cfg.lookback.max(3);
    let peer_by_time: HashMap<i64, &Bar> = peer.iter().map(|c| (c.time, c)).collect();
    let aligned: Vec<(&Bar, &Bar)> = primary
        .iter()
        .filter_map(|p| peer_by_time.get(&p.time).map(|q| (p, *q)))
        .collect();
    if aligned.len() <= lb + 1 {
        return None;
    }
    let last_idx = aligned.len() - 1;
    // Refuse stale peer history: the latest primary candle must align with a closed peer candle.
    if aligned[last_idx].0.time != last_p.time {
        return None;
    }
    let p_bars: Vec<Bar> = aligned.iter().map(|(p, _)| (*p).clone()).collect();
    let step = p_bars
        .windows(2)
        .map(|w| w[1].time - w[0].time)
        .filter(|&d| d > 0)
        .min()
        .unwrap_or(3600);

    let is_full_engulfing = |idx: usize, side: Side| -> bool {
        if idx == 0 {
            return false;
        }
        let prev = &p_bars[idx - 1];
        let curr = &p_bars[idx];
        match side {
            Side::Buy => prev.close < prev.open && curr.close > curr.open && curr.close > prev.high,
            Side::Sell => prev.close > prev.open && curr.close < curr.open && curr.close < prev.low,
        }
    };

    let in_htf_irl = |idx: usize, side: Side| -> bool {
        let htf_sec = step * 4;
        let window_start = idx.saturating_sub(240);
        let mut htf: Vec<Bar> = Vec::new();
        for b in &p_bars[window_start..=idx] {
            let bucket = b.time.div_euclid(htf_sec) * htf_sec;
            match htf.last_mut() {
                Some(x) if x.time == bucket => {
                    x.high = x.high.max(b.high);
                    x.low = x.low.min(b.low);
                    x.close = b.close;
                    x.volume += b.volume;
                }
                _ => htf.push(Bar { time: bucket, ..*b }),
            }
        }
        if htf.len() < 4 {
            return false;
        }
        htf.pop();
        let fvgs = crate::markup::gaps::gaps(&htf, htf_sec, 0.0, 0);
        let curr = &p_bars[idx];
        let want_bull = side == Side::Buy;
        fvgs.iter()
            .any(|g| g.bullish == want_bull && !g.inverted && curr.low <= g.hi && curr.high >= g.lo)
    };

    // Candidate sweep bar `i`: either the latest bar itself, or 1 bar prior if
    // waiting for a next-bar strict full-range engulfing confirmation.
    let candidates: &[usize] = if cfg.require_full_engulfing && last_idx > lb {
        &[last_idx, last_idx - 1]
    } else {
        &[last_idx]
    };

    for &i in candidates {
        if i < lb {
            continue;
        }
        let (p, q) = aligned[i];
        let p_prev_low = aligned[i - lb..i]
            .iter()
            .map(|(b, _)| b.low)
            .fold(f64::INFINITY, f64::min);
        let q_prev_low = aligned[i - lb..i]
            .iter()
            .map(|(_, b)| b.low)
            .fold(f64::INFINITY, f64::min);
        let p_prev_high = aligned[i - lb..i]
            .iter()
            .map(|(b, _)| b.high)
            .fold(f64::NEG_INFINITY, f64::max);
        let q_prev_high = aligned[i - lb..i]
            .iter()
            .map(|(_, b)| b.high)
            .fold(f64::NEG_INFINITY, f64::max);

        let (bull_swept, bull_stronger, bear_swept, bear_stronger) = if !cfg.inverted_peer {
            let bs = p.low < p_prev_low && q.low > q_prev_low && p.close > p_prev_low;
            let bhl = cfg.two_swing_stop
                && q.low < q_prev_low
                && p.low > p_prev_low
                && q.close > q_prev_low
                && p.close > p.open;
            let ss = p.high > p_prev_high && q.high < q_prev_high && p.close < p_prev_high;
            let slh = cfg.two_swing_stop
                && q.high > q_prev_high
                && p.high < p_prev_high
                && q.close < q_prev_high
                && p.close < p.open;
            (bs, bhl, ss, slh)
        } else {
            let bs = p.low < p_prev_low && q.high < q_prev_high && p.close > p_prev_low;
            let bhl = cfg.two_swing_stop
                && q.high > q_prev_high
                && p.low > p_prev_low
                && q.close < q_prev_high
                && p.close > p.open;
            let ss = p.high > p_prev_high && q.low > q_prev_low && p.close < p_prev_high;
            let slh = cfg.two_swing_stop
                && q.low < q_prev_low
                && p.high < p_prev_high
                && q.close > q_prev_low
                && p.close < p.open;
            (bs, bhl, ss, slh)
        };

        let Some((side, primary_swept)) = (if bull_swept || bull_stronger {
            Some((Side::Buy, bull_swept))
        } else if bear_swept || bear_stronger {
            Some((Side::Sell, bear_swept))
        } else {
            None
        }) else {
            continue;
        };

        if cfg.require_htf_irl && !in_htf_irl(i, side) {
            continue;
        }
        if cfg.require_full_engulfing && !is_full_engulfing(last_idx, side) {
            continue;
        }
        let stop_anchor = match side {
            Side::Buy => {
                if cfg.two_swing_stop && !primary_swept {
                    p_prev_low.min(p.low).min(p_bars[last_idx].low)
                } else {
                    p.low.min(p_bars[last_idx].low)
                }
            }
            Side::Sell => {
                if cfg.two_swing_stop && !primary_swept {
                    p_prev_high.max(p.high).max(p_bars[last_idx].high)
                } else {
                    p.high.max(p_bars[last_idx].high)
                }
            }
        };
        let rel = if cfg.inverted_peer {
            "inverse"
        } else {
            "correlated"
        };
        let way = if side == Side::Buy {
            "bullish"
        } else {
            "bearish"
        };
        return Some(crate::rules::strategy::Signal {
            side,
            stop_anchor,
            target: None,
            reason: format!("{way} SMT divergence vs {rel} {peer_symbol}"),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bullish_smt_enters_on_peer_non_confirmation_and_hits_target() {
        let mut p = Vec::new();
        let mut q = Vec::new();
        for i in 0..30_i64 {
            let t = 1_700_000_000 + i * 3600;
            let (po, ph, pl, pc) = if i < 20 {
                (100.0, 102.0, 99.0, 100.5)
            } else if i == 20 {
                // Primary sweeps below 99.0 to 97.5 and reclaims 100.0.
                (100.0, 100.5, 97.5, 100.0)
            } else if i == 22 {
                // Rally hits 2R target.
                (101.0, 112.0, 100.5, 111.0)
            } else {
                (100.5, 101.5, 99.5, 101.0)
            };
            let (qo, qh, ql, qc) = if i == 20 {
                // Correlated peer holds HIGHER low (99.5 > 99.0) -> bullish SMT!
                (100.0, 101.0, 99.5, 100.5)
            } else {
                (100.0, 102.0, 99.0, 100.5)
            };
            p.push(Bar {
                time: t,
                open: po,
                high: ph,
                low: pl,
                close: pc,
                volume: 100.0,
            });
            q.push(Bar {
                time: t,
                open: qo,
                high: qh,
                low: ql,
                close: qc,
                volume: 100.0,
            });
        }
        let rep = replay_smt(
            "NAS100",
            "SPX500",
            &p,
            &q,
            SmtConfig {
                lookback: 10,
                stop_atr: 1.0,
                target_r: 2.0,
                spread: 0.0,
                ..Default::default()
            },
        );
        assert_eq!(rep.aligned_bars, 30);
        assert_eq!(rep.trades, 1);
        assert_eq!(rep.wins, 1);
        assert_eq!(rep.sample[0].side, Side::Buy);
        assert!(rep.total_r > 1.5);
    }

    #[test]
    fn inverted_peer_smt_with_full_engulfing_confirms_eurusd_vs_dxy() {
        let mut p = Vec::new();
        let mut q = Vec::new();
        for i in 0..30_i64 {
            let t = 1_700_000_000 + i * 3600;
            let (po, ph, pl, pc) = if i < 19 {
                (1.1000, 1.1020, 1.0990, 1.1005)
            } else if i == 19 {
                // Prior bearish candle before engulfing.
                (1.1005, 1.1008, 1.0992, 1.0994)
            } else if i == 20 {
                // EURUSD sweeps low (1.0975 < 1.0990) and closes strictly above bar 19's high (1.1012 > 1.1008)!
                (1.0994, 1.1015, 1.0975, 1.1012)
            } else if i == 22 {
                (1.1015, 1.1150, 1.1010, 1.1140)
            } else {
                (1.1010, 1.1020, 1.1000, 1.1012)
            };
            let (qo, qh, ql, qc) = if i == 20 {
                // DXY (inverted peer) FAILS to make a higher high (104.5 < 105.0) -> bullish SMT on EURUSD!
                (104.0, 104.5, 103.5, 103.8)
            } else {
                (104.0, 105.0, 103.5, 104.2)
            };
            p.push(Bar {
                time: t,
                open: po,
                high: ph,
                low: pl,
                close: pc,
                volume: 100.0,
            });
            q.push(Bar {
                time: t,
                open: qo,
                high: qh,
                low: ql,
                close: qc,
                volume: 100.0,
            });
        }
        let rep = replay_smt(
            "EURUSD",
            "DXY",
            &p,
            &q,
            SmtConfig {
                lookback: 10,
                stop_atr: 1.0,
                target_r: 2.0,
                spread: 0.0,
                inverted_peer: true,
                require_full_engulfing: true,
                two_swing_stop: true,
                require_htf_irl: false,
            },
        );
        assert_eq!(rep.trades, 1);
        assert_eq!(rep.wins, 1);
        assert_eq!(rep.sample[0].side, Side::Buy);
        // Live single-bar evaluator agrees on the exact signal bar (index 20).
        let live_sig = smt_signal(
            &p[..=20],
            &q[..=20],
            "DXY",
            SmtConfig {
                lookback: 10,
                stop_atr: 1.0,
                target_r: 2.0,
                spread: 0.0,
                inverted_peer: true,
                require_full_engulfing: true,
                two_swing_stop: true,
                require_htf_irl: false,
            },
        )
        .expect("live smt_signal should trigger on bar 20");
        assert_eq!(live_sig.side, Side::Buy);
        assert!((live_sig.stop_anchor - 1.0975).abs() < 1e-6);
    }
}
