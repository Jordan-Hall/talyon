//! Strictly causal out-of-distribution & unseen-market validator using the real production
//! Rust `PerMarketModel` + `CompiledNexusKernel` (`f32` SIMD) + `extract_mtf_v6_features`.
//!
//! Usage: `cargo run --release ... --example unseen_validate -- <input.json>`

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use talyon_core::market_models::{CrossAssetContext, PerMarketModel};
use talyon_core::model::Bar;
use talyon_core::nexus_fast::{CompiledNexusKernel, NexusScratch};

#[derive(Deserialize)]
struct Job {
    suite: String,
    model_path: String,
    unseen_market: String,
    tf: String,
    cost_r: f64,
    horizon_bars: usize,
    #[serde(default)]
    min_ts: i64,
    bars: Vec<Bar>,
    #[serde(default)]
    peer1_bars: Vec<Bar>,
    #[serde(default)]
    peer2_bars: Vec<Bar>,
    // Optional pre-extracted daily stock/futures matrix mode (28f + 16x6 seq)
    #[serde(default)]
    features: Vec<Vec<f64>>,
    #[serde(default)]
    seqs: Vec<Vec<[f64; 6]>>,
    #[serde(default)]
    lr: Vec<f64>,
    #[serde(default)]
    sr: Vec<f64>,
    #[serde(default)]
    timestamps: Vec<i64>,
}

#[derive(Serialize)]
struct JobResult {
    suite: String,
    model: String,
    unseen_market: String,
    tf: String,
    trades: usize,
    win_rate: f64,
    net_r: f64,
    pf: f64,
    max_dd_r: f64,
    first_ts: i64,
    last_ts: i64,
    avg_us_per_bar: f64,
}

fn eval_job(job: &Job) -> Result<JobResult, String> {
    let raw = std::fs::read_to_string(&job.model_path)
        .map_err(|e| format!("read {}: {e}", job.model_path))?;
    let mm: PerMarketModel =
        serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", job.model_path))?;

    if !job.features.is_empty() {
        let Some(ref nk) = mm.nexus else {
            return Err("no nexus kernel in model".into());
        };
        let compiled =
            CompiledNexusKernel::compile(nk).ok_or_else(|| "invalid nexus kernel".to_string())?;
        let mut scratch = NexusScratch::new(&compiled);
        let n = job.features.len();
        let mut trades_r: Vec<f64> = Vec::new();
        let mut next_free = 0usize;
        let t0 = std::time::Instant::now();
        for i in 0..n {
            if i < next_free {
                continue;
            }
            let x_raw = &job.features[i];
            if x_raw.len() != mm.mean.len() {
                continue;
            }
            let mut x_norm = vec![0.0f64; x_raw.len()];
            for j in 0..x_raw.len() {
                let s = mm.std[j].max(1e-6);
                x_norm[j] = ((x_raw[j] - mm.mean[j]) / s).clamp(-8.0, 8.0);
            }
            let seq_opt = job.seqs.get(i).map(|s| s.as_slice());
            let out = compiled.predict_fast(&x_norm, seq_opt, None, &mut scratch);
            let pb = out.probs[0];
            let ps = out.probs[1];
            if pb >= mm.gate_prob && (pb - ps) >= mm.gate_gap {
                trades_r.push(job.lr[i]);
                next_free = i + job.horizon_bars;
            } else if ps >= mm.gate_prob && (ps - pb) >= mm.gate_gap {
                trades_r.push(job.sr[i]);
                next_free = i + job.horizon_bars;
            }
        }
        let elapsed_us = t0.elapsed().as_secs_f64() * 1e6;
        let avg_us = if n > 0 { elapsed_us / n as f64 } else { 0.0 };
        let (mut gw, mut gl, mut wins_cnt, mut eq, mut peak, mut max_dd) =
            (0.0, 0.0, 0usize, 0.0, 0.0, 0.0);
        for &r in &trades_r {
            if r > 0.0 {
                gw += r;
                wins_cnt += 1;
            } else {
                gl -= r;
            }
            eq += r;
            if eq > peak {
                peak = eq;
            }
            let dd = peak - eq;
            if dd > max_dd {
                max_dd = dd;
            }
        }
        let pf = if gl > 1e-9 {
            gw / gl
        } else if gw > 0.0 {
            99.0
        } else {
            0.0
        };
        let wr = if !trades_r.is_empty() {
            100.0 * wins_cnt as f64 / trades_r.len() as f64
        } else {
            0.0
        };
        return Ok(JobResult {
            suite: job.suite.clone(),
            model: format!("{}:{}", mm.symbol, mm.model_name),
            unseen_market: job.unseen_market.clone(),
            tf: job.tf.clone(),
            trades: trades_r.len(),
            win_rate: (wr * 10.0).round() / 10.0,
            net_r: (eq * 100.0).round() / 100.0,
            pf: (pf * 1000.0).round() / 1000.0,
            max_dd_r: (max_dd * 100.0).round() / 100.0,
            first_ts: *job.timestamps.first().unwrap_or(&0),
            last_ts: *job.timestamps.last().unwrap_or(&0),
            avg_us_per_bar: (avg_us * 10.0).round() / 10.0,
        });
    }

    let n = job.bars.len();
    if n < 150 + job.horizon_bars {
        return Err(format!("not enough bars ({n}) for {}", job.unseen_market));
    }

    // Precompute causal ATR14
    let mut tr = vec![0.0; n];
    for i in 1..n {
        let b = &job.bars[i];
        let pc = job.bars[i - 1].close;
        tr[i] = (b.high - b.low)
            .max((b.high - pc).abs())
            .max((b.low - pc).abs());
    }
    let mut atr = vec![0.0; n];
    for i in 14..n {
        let s: f64 = tr[i - 13..=i].iter().sum();
        atr[i] = s / 14.0;
    }

    let mut trades_r: Vec<f64> = Vec::new();
    let mut next_free: usize = 0;
    let mut eval_count: usize = 0;
    let t0 = std::time::Instant::now();

    let mut p1_end = 0usize;
    let mut p2_end = 0usize;
    let start_i = 120usize;

    for i in start_i..(n - job.horizon_bars - 1) {
        let bar_ts = job.bars[i].time;
        if bar_ts < job.min_ts || i < next_free {
            continue;
        }
        if atr[i] <= 0.0 {
            continue;
        }
        // Strictly causal peer slicing: ONLY peer bars with time <= current closed bar time!
        while p1_end < job.peer1_bars.len() && job.peer1_bars[p1_end].time <= bar_ts {
            p1_end += 1;
        }
        while p2_end < job.peer2_bars.len() && job.peer2_bars[p2_end].time <= bar_ts {
            p2_end += 1;
        }
        let win_start = i.saturating_sub(260);
        let p1_slice = if p1_end >= 25 {
            Some(&job.peer1_bars[p1_end.saturating_sub(260)..p1_end])
        } else {
            None
        };
        let p2_slice = if p2_end >= 25 {
            Some(&job.peer2_bars[p2_end.saturating_sub(260)..p2_end])
        } else {
            None
        };
        let cross = CrossAssetContext {
            peer1_bars: p1_slice,
            peer2_bars: p2_slice,
            vix_z_lag1: 0.0,
            tnx_ret5_lag1: 0.0,
        };
        let Some((probs, _, _)) =
            mm.predict_bars_with_cross_context(&job.bars[win_start..=i], None, Some(&cross))
        else {
            continue;
        };
        eval_count += 1;

        let p_buy = probs[0];
        let p_sell = probs[1];
        let side: i32 = if p_buy >= mm.gate_prob && (p_buy - p_sell) >= mm.gate_gap {
            1
        } else if p_sell >= mm.gate_prob && (p_sell - p_buy) >= mm.gate_gap {
            -1
        } else {
            0
        };
        if side == 0 {
            continue;
        }

        let entry = job.bars[i].close;
        let risk = (atr[i] * mm.sl_mult.max(0.8)).max(entry * 1e-4);
        let rr = (mm.tp_mult / mm.sl_mult.max(0.5)).clamp(1.2, 2.5);
        let tp = entry + (side as f64) * rr * risk;
        let sl = entry - (side as f64) * risk;
        let mut r_out: Option<f64> = None;
        let mut exit_idx = i + job.horizon_bars;
        for j in (i + 1)..=(i + job.horizon_bars) {
            let b = &job.bars[j];
            if side == 1 {
                if b.low <= sl {
                    r_out = Some(-1.0);
                    exit_idx = j;
                    break;
                }
                if b.high >= tp {
                    r_out = Some(rr);
                    exit_idx = j;
                    break;
                }
            } else {
                if b.high >= sl {
                    r_out = Some(-1.0);
                    exit_idx = j;
                    break;
                }
                if b.low <= tp {
                    r_out = Some(rr);
                    exit_idx = j;
                    break;
                }
            }
        }
        let raw_r = r_out.unwrap_or_else(|| {
            (side as f64) * (job.bars[i + job.horizon_bars].close - entry) / risk
        });
        trades_r.push(raw_r - job.cost_r);
        next_free = exit_idx + 1;
    }

    let elapsed_us = t0.elapsed().as_secs_f64() * 1e6;
    let avg_us = if eval_count > 0 {
        elapsed_us / eval_count as f64
    } else {
        0.0
    };

    let mut gw = 0.0;
    let mut gl = 0.0;
    let mut wins_cnt = 0usize;
    let mut eq = 0.0;
    let mut peak = 0.0;
    let mut max_dd = 0.0;
    for &r in &trades_r {
        if r > 0.0 {
            gw += r;
            wins_cnt += 1;
        } else {
            gl -= r;
        }
        eq += r;
        if eq > peak {
            peak = eq;
        }
        let dd = peak - eq;
        if dd > max_dd {
            max_dd = dd;
        }
    }
    let pf = if gl > 1e-9 {
        gw / gl
    } else if gw > 0.0 {
        99.0
    } else {
        0.0
    };
    let wr = if !trades_r.is_empty() {
        100.0 * wins_cnt as f64 / trades_r.len() as f64
    } else {
        0.0
    };

    Ok(JobResult {
        suite: job.suite.clone(),
        model: format!("{}:{}", mm.symbol, mm.model_name),
        unseen_market: job.unseen_market.clone(),
        tf: job.tf.clone(),
        trades: trades_r.len(),
        win_rate: (wr * 10.0).round() / 10.0,
        net_r: (eq * 100.0).round() / 100.0,
        pf: (pf * 1000.0).round() / 1000.0,
        max_dd_r: (max_dd * 100.0).round() / 100.0,
        first_ts: job.bars[start_i].time,
        last_ts: job.bars[n - 1].time,
        avg_us_per_bar: (avg_us * 10.0).round() / 10.0,
    })
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .expect("usage: unseen_validate <jobs.json>");
    let raw = std::fs::read_to_string(&path).expect("read jobs json");
    let jobs: Vec<Job> = serde_json::from_str(&raw).expect("parse jobs json");
    let mut out = Vec::new();
    for j in &jobs {
        match eval_job(j) {
            Ok(r) => out.push(r),
            Err(e) => eprintln!("skip {}: {e}", j.unseen_market),
        }
    }
    println!("{}", serde_json::to_string_pretty(&out).unwrap());
}
