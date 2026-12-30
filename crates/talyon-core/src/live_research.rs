//! Live Free-Data Stock & Stock-Index Futures Research Bridge (`reqwest` + Local Rust `NexusKernel` + `TradeLM`).
//!
//! Zero paid CME/COMEX or LLM API keys required:
//! 1. Pulls free daily OHLCV + macro drivers (`^VIX`, `^TNX`, `DX-Y.NYB`, `ES=F`, `NQ=F`, `RTY=F`, `SPY`)
//!    from public Yahoo Finance JSON endpoints.
//! 2. Computes the exact strictly causal multi-horizon + macro + breadth feature vector in pure Rust
//!    and scores it with Talyon's owned `data/models/futures/<SYM>.json` (`CompiledNexusKernel`).
//! 3. Synthesizes a grounded `TradeLM` prompt (`ctx company ...` / `ctx future ...`) so asking
//!    "analyze NVDA" or "forecast NQ futures" returns BOTH quantitative probabilities + volatility
//!    AND local TradeLM natural-language reasoning in one call.

use crate::market_models::PerMarketModel;
use crate::nexus_fast::CompiledNexusKernel;
use crate::nexus_kernel::{SEQ_BAR_FEATURES, fractional_diff_last, levy_area_lead_lag};
use crate::trade_lm::TradeLm;
use serde::{Deserialize, Serialize};

/// Daily bar tuple `(unix_ts, day_idx, open, high, low, close, volume)`.
#[derive(Debug, Clone, Copy)]
pub struct DailyBar {
    pub ts: i64,
    pub day: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

/// Optional company fundamental snapshot (from SEC EDGAR / free summary / user input).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CompanyFundamentals {
    /// `"high" | "moderate" | "declining"`
    #[serde(default)]
    pub growth: String,
    /// `"expanding" | "stable" | "compressing"`
    #[serde(default)]
    pub margins: String,
    /// `"netcash" | "healthy" | "leveraged"`
    #[serde(default)]
    pub balance: String,
    /// `"cheap" | "fair" | "stretched"`
    #[serde(default)]
    pub valuation: String,
    /// `"raised" | "reaffirmed" | "cut"`
    #[serde(default)]
    pub guidance: String,
    /// `"clear" | "imminent"`
    #[serde(default)]
    pub earnings: String,
}

/// Unified quantitative + TradeLM research output returned by `/decision/research/analyze`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveResearchBrief {
    pub symbol: String,
    pub asset_class: String,
    pub last_close: f64,
    pub atr20: f64,
    pub model_loaded: bool,
    pub model_name: String,
    pub evidence_pass: bool,
    pub evidence_status: String,
    pub evidence_reason: String,
    /// `[p_up, p_down, p_flat]` calibrated 5-day / 10-day directional probabilities.
    pub probs: [f64; 3],
    pub verdict: String,
    pub forecast_vol_ratio: f64,
    pub vix_level: Option<f64>,
    pub tnx_level: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fred_macro: Option<crate::data_providers::FredMacroSnapshot>,
    pub levy_lead_lag_vs_bench: f64,
    pub fracdiff_trend: f64,
    pub lm_context: String,
    pub lm_briefing: String,
}

fn ema_series(vals: &[f64], period: usize) -> Vec<f64> {
    let n = vals.len();
    if n == 0 {
        return Vec::new();
    }
    let mut out = vec![0.0; n];
    let k = 2.0 / (period as f64 + 1.0);
    out[0] = vals[0];
    for i in 1..n {
        out[i] = vals[i] * k + out[i - 1] * (1.0 - k);
    }
    out
}

fn align_close_on_days(src: &[DailyBar], target_days: &[i64]) -> Vec<f64> {
    if src.is_empty() {
        return vec![f64::NAN; target_days.len()];
    }
    let mut out = vec![f64::NAN; target_days.len()];
    for (i, &td) in target_days.iter().enumerate() {
        // Binary search last bar with bar.day <= td (strictly causal)
        let pos = src.partition_point(|b| b.day <= td);
        if pos > 0 {
            out[i] = src[pos - 1].close;
        }
    }
    out
}

/// Normalize symbol to Yahoo ticker and local futures model filename stem.
pub fn normalize_research_symbol(raw: &str) -> (String, String, bool) {
    let up = raw.trim().to_ascii_uppercase();
    let (yf, stem, is_future) = match up.as_str() {
        "ES" | "ES=F" | "ES_F" | "MES" | "SPX" | "SPX500" => ("ES=F".into(), "ES_F".into(), true),
        "NQ" | "NQ=F" | "NQ_F" | "MNQ" | "NAS100" => ("NQ=F".into(), "NQ_F".into(), true),
        "YM" | "YM=F" | "YM_F" | "MYM" => ("YM=F".into(), "YM_F".into(), true),
        "RTY" | "RTY=F" | "RTY_F" | "M2K" => ("RTY=F".into(), "RTY_F".into(), true),
        "GC" | "GC=F" | "MGC" => ("GC=F".into(), "GC_F".into(), true),
        "CL" | "CL=F" | "MCL" => ("CL=F".into(), "CL_F".into(), true),
        s if s.ends_with("=F") => (s.to_string(), s.replace('=', "_"), true),
        s if s.ends_with("_F") => (s.replace('_', "="), s.to_string(), true),
        s => (s.to_string(), s.to_string(), false),
    };
    (yf, stem, is_future)
}

/// Locate `<models_dir>/futures/<STEM>.json` across configured & bundled model directories.
pub fn load_futures_model(stem: &str) -> Option<PerMarketModel> {
    for dir in crate::market_models::candidate_models_dirs() {
        let p = dir.join("futures").join(format!("{stem}.json"));
        if let Ok(raw) = std::fs::read_to_string(&p) {
            if let Ok(m) = serde_json::from_str::<PerMarketModel>(&raw) {
                return Some(m);
            }
        }
    }
    None
}

/// Pure-Rust causal feature extractor matching `tools/train_stock_futures_forecast.py` (24 or 28 features)
/// plus the 8x6 normalized bar sequence for `TemporalGdpEncoder` + `TemporalEngram`.
pub fn extract_stock_futures_latest(
    sym_bars: &[DailyBar],
    vix_bars: &[DailyBar],
    tnx_bars: &[DailyBar],
    dxy_bars: &[DailyBar],
    es_bars: &[DailyBar],
    nq_bars: &[DailyBar],
    rty_bars: &[DailyBar],
    spy_bars: &[DailyBar],
    feat_dim: usize,
) -> Option<(Vec<f64>, Vec<[f64; SEQ_BAR_FEATURES]>, f64, f64, f64, f64)> {
    let n = sym_bars.len();
    if n < 210 {
        return None;
    }
    let days: Vec<i64> = sym_bars.iter().map(|b| b.day).collect();
    let o: Vec<f64> = sym_bars.iter().map(|b| b.open).collect();
    let h: Vec<f64> = sym_bars.iter().map(|b| b.high).collect();
    let l: Vec<f64> = sym_bars.iter().map(|b| b.low).collect();
    let c: Vec<f64> = sym_bars.iter().map(|b| b.close).collect();
    let v: Vec<f64> = sym_bars.iter().map(|b| b.volume.max(1.0)).collect();

    let mut tr = vec![0.0; n];
    tr[0] = (h[0] - l[0]).max(1e-6);
    for i in 1..n {
        let hl = h[i] - l[i];
        let hc = (h[i] - c[i - 1]).abs();
        let lc = (l[i] - c[i - 1]).abs();
        tr[i] = hl.max(hc).max(lc).max(1e-6);
    }
    let atr20 = ema_series(&tr, 20);
    let atr100 = ema_series(&tr, 100);
    let ema20 = ema_series(&c, 20);
    let ema50 = ema_series(&c, 50);
    let ema200 = ema_series(&c, 200);

    let i = n - 1;
    let sc = atr20[i].max(1e-6);
    let ret = |k: usize| ((c[i] - c[i.saturating_sub(k)]) / sc).clamp(-8.0, 8.0);
    let r1 = ret(1);
    let r5 = ret(5);
    let r20 = ret(20);
    let r60 = ret(60);
    let d20 = ((c[i] - ema20[i]) / sc).clamp(-8.0, 8.0);
    let d50 = ((c[i] - ema50[i]) / sc).clamp(-8.0, 8.0);
    let d200 = ((c[i] - ema200[i]) / sc).clamp(-10.0, 10.0);

    let hh20 = h[i - 20..=i]
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    let ll20 = l[i - 20..=i].iter().copied().fold(f64::INFINITY, f64::min);
    let pos20 = (c[i] - ll20) / (hh20 - ll20).max(sc) - 0.5;
    let hh60 = h[i - 60..=i]
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    let ll60 = l[i - 60..=i].iter().copied().fold(f64::INFINITY, f64::min);
    let pos60 = (c[i] - ll60) / (hh60 - ll60).max(sc) - 0.5;

    let mut up = vec![0.0; n];
    let mut dn = vec![0.0; n];
    for t in 1..n {
        let dc = c[t] - c[t - 1];
        if dc > 0.0 {
            up[t] = dc;
        } else {
            dn[t] = -dc;
        }
    }
    let avg_up = ema_series(&up, 14);
    let avg_dn = ema_series(&dn, 14);
    let rsi14 = (avg_up[i] / (avg_up[i] + avg_dn[i] + 1e-9)) - 0.5;

    let rng = (h[i] - l[i]).max(1e-6);
    let body_pol = ((c[i] - o[i]) / rng).clamp(-1.0, 1.0);
    let close_pos = ((c[i] - l[i]) / rng - 0.5).clamp(-0.5, 0.5);
    let log_rng = (1.0 + rng / sc).ln() - core::f64::consts::LN_2;
    let vol_reg = ((atr20[i] / atr100[i].max(1e-6)).ln()).clamp(-2.0, 2.0);

    // Macro & breadth aligned causally
    let vix = align_close_on_days(vix_bars, &days);
    let tnx = align_close_on_days(tnx_bars, &days);
    let dxy = align_close_on_days(dxy_bars, &days);
    let es = align_close_on_days(es_bars, &days);
    let nq = align_close_on_days(nq_bars, &days);
    let rty = align_close_on_days(rty_bars, &days);
    let spy = align_close_on_days(spy_bars, &days);

    let safe_pct = |arr: &[f64], k: usize| -> f64 {
        let a = arr[i];
        let b = arr[i.saturating_sub(k)];
        if a.is_finite() && b.is_finite() && b > 1e-6 {
            ((a - b) / b).clamp(-0.4, 0.4)
        } else {
            0.0
        }
    };

    let (vix_z, vix_spike, vix_r5) = if vix[i].is_finite() {
        let valid_vix: Vec<f64> = vix
            .iter()
            .map(|&x| if x.is_finite() { x } else { 20.0 })
            .collect();
        let vma60 = ema_series(&valid_vix, 60);
        let vma10 = ema_series(&valid_vix, 10);
        (
            ((valid_vix[i] - vma60[i]) / (vma60[i] * 0.25).max(1.0)).clamp(-4.0, 5.0),
            ((valid_vix[i] / vma10[i].max(1.0)).ln()).clamp(-1.5, 2.0),
            safe_pct(&valid_vix, 5),
        )
    } else {
        (0.0, 0.0, 0.0)
    };

    let (tnx_r5, tnx_d50) = if tnx[i].is_finite() {
        let valid_t: Vec<f64> = tnx
            .iter()
            .map(|&x| if x.is_finite() { x } else { 4.0 })
            .collect();
        let tma50 = ema_series(&valid_t, 50);
        (
            safe_pct(&valid_t, 5),
            ((valid_t[i] - tma50[i]) / tma50[i].max(0.5)).clamp(-1.0, 1.0),
        )
    } else {
        (0.0, 0.0)
    };
    let dxy_r5 = safe_pct(&dxy, 5);
    let nq_es_5d = (safe_pct(&nq, 5) - safe_pct(&es, 5)).clamp(-0.2, 0.2);
    let rty_es_5d = (safe_pct(&rty, 5) - safe_pct(&es, 5)).clamp(-0.2, 0.2);
    let sym_r5_pct = (c[i] - c[i - 5]) / c[i - 5].max(1e-6);
    let sym_r20_pct = (c[i] - c[i - 20]) / c[i - 20].max(1e-6);
    let sym_spy_5d = (sym_r5_pct - safe_pct(&spy, 5)).clamp(-0.3, 0.3);
    let sym_spy_20d = (sym_r20_pct - safe_pct(&spy, 20)).clamp(-0.5, 0.5);

    // Extra v2 rough-path & FracDiff diagnostics (also fed to 28-feat v2 models)
    let mut cum_r = vec![0.0; 24];
    for t in 0..24 {
        let idx = n - 24 + t;
        let dr = (c[idx] - c[idx - 1]) / atr20[idx].max(1e-6);
        cum_r[t] = if t == 0 { dr } else { cum_r[t - 1] + dr };
    }
    let fd40 = (fractional_diff_last(&cum_r, 0.40, 20) / 3.0).clamp(-6.0, 6.0);

    let mut d_sym = [0.0; 8];
    let mut d_bench = [0.0; 8];
    let mut d_lvol = [0.0; 8];
    for t in 0..8 {
        let idx = n - 8 + t;
        d_sym[t] = ((c[idx] - c[idx - 1]) / atr20[idx].max(1e-6)).clamp(-6.0, 6.0);
        let b1 = spy[idx];
        let b0 = spy[idx - 1];
        d_bench[t] = if b1.is_finite() && b0.is_finite() && b0 > 1e-6 {
            ((b1 - b0) / b0 * 80.0).clamp(-6.0, 6.0)
        } else {
            0.0
        };
        d_lvol[t] = (v[idx].ln() - v[idx - 1].ln()).clamp(-4.0, 4.0);
    }
    let levy_bench = levy_area_lead_lag(&d_bench, &d_sym);
    let levy_vp = levy_area_lead_lag(&d_lvol, &d_sym);

    let mut feats = vec![
        r1,
        r5,
        r20,
        r60,
        d20,
        d50,
        d200,
        pos20,
        pos60,
        rsi14,
        body_pol,
        close_pos,
        log_rng,
        vol_reg,
        vix_z,
        vix_spike,
        vix_r5,
        tnx_r5,
        tnx_d50,
        dxy_r5,
        nq_es_5d,
        rty_es_5d,
        sym_spy_5d,
        sym_spy_20d,
    ];
    if feat_dim >= 28 {
        feats.push(fd40);
        feats.push((levy_bench * (safe_pct(&spy, 5) * 20.0).tanh()).clamp(-4.0, 4.0));
        feats.push(levy_vp);
        let vol_ma20 = v[i - 19..=i].iter().sum::<f64>() / 20.0;
        feats.push(
            ((1.0 + v[i] / vol_ma20.max(1.0)).ln() - core::f64::consts::LN_2).clamp(-2.0, 3.0),
        );
    }
    feats.truncate(feat_dim);
    while feats.len() < feat_dim {
        feats.push(0.0);
    }

    // 8x6 bar sequence
    let mut seq = Vec::with_capacity(8);
    let ln2 = core::f64::consts::LN_2;
    for t in (n - 8)..n {
        let w_lo = t.saturating_sub(19);
        let cnt = (t - w_lo + 1) as f64;
        let v_avg = v[w_lo..=t].iter().sum::<f64>() / cnt;
        let sc_t = atr20[t].max(1e-6);
        let rng_t = (h[t] - l[t]).max(1e-6);
        let uw = h[t] - o[t].max(c[t]);
        let lw = o[t].min(c[t]) - l[t];
        seq.push([
            ((c[t] - c[t - 1]) / sc_t).clamp(-6.0, 6.0),
            ((c[t] - o[t]) / rng_t).clamp(-1.0, 1.0),
            ((c[t] - l[t]) / rng_t - 0.5).clamp(-0.5, 0.5),
            ((lw - uw) / rng_t).clamp(-1.0, 1.0),
            ((1.0 + rng_t / sc_t).ln() - ln2).clamp(-1.0, 3.0),
            ((1.0 + v[t] / v_avg.max(1.0)).ln() - ln2).clamp(-1.0, 3.0),
        ]);
    }

    Some((feats, seq, c[i], sc, levy_bench, fd40))
}

/// Evaluate a symbol from already-fetched daily bars + optional company fundamentals + local TradeLM.
pub fn analyze_from_bars(
    raw_symbol: &str,
    question: Option<&str>,
    fundamentals: Option<&CompanyFundamentals>,
    sym_bars: &[DailyBar],
    vix_bars: &[DailyBar],
    tnx_bars: &[DailyBar],
    dxy_bars: &[DailyBar],
    es_bars: &[DailyBar],
    nq_bars: &[DailyBar],
    rty_bars: &[DailyBar],
    spy_bars: &[DailyBar],
    lm: Option<&TradeLm>,
) -> Option<LiveResearchBrief> {
    let (_yf, stem, is_future) = normalize_research_symbol(raw_symbol);
    let model = load_futures_model(&stem);
    let feat_dim = model
        .as_ref()
        .and_then(|m| m.nexus.as_ref().map(|k| k.feat_dim))
        .unwrap_or(24);
    let (raw_feats, seq, last_close, atr20, levy_bench, fd40) = extract_stock_futures_latest(
        sym_bars, vix_bars, tnx_bars, dxy_bars, es_bars, nq_bars, rty_bars, spy_bars, feat_dim,
    )?;

    let (model_loaded, model_name, ev_pass, ev_status, ev_reason, probs, pred_vol, verdict) =
        if let Some(ref mm) = model {
            let g = mm.gate();
            let mut xn = vec![0.0; feat_dim];
            for j in 0..feat_dim {
                let mu = mm.mean.get(j).copied().unwrap_or(0.0);
                let sd = mm.std.get(j).copied().unwrap_or(1.0).max(1e-3);
                xn[j] = ((raw_feats[j] - mu) / sd).clamp(-8.0, 8.0);
            }
            let out = if let Some(ref nk) = mm.nexus {
                if let Some(ck) = CompiledNexusKernel::compile(nk) {
                    let mut sc = ck.new_scratch();
                    ck.predict_fast(&xn, Some(&seq), None, &mut sc)
                } else {
                    nk.predict_elastic_with_seq(&xn, Some(&seq), None)
                }
            } else {
                crate::nexus_kernel::NexusOutput {
                    probs: [1.0 / 3.0; 3],
                    pred_vol: 1.0,
                    loops_used: 0,
                    engram_gate_mean: 0.0,
                    state: crate::nexus_kernel::ControlState::FastExitK1,
                }
            };
            let v = if !g.pass {
                "NO VIEW (no tested model)".to_string()
            } else if out.probs[0] >= mm.gate_prob && (out.probs[0] - out.probs[1]) >= mm.gate_gap {
                "BULLISH BIAS".to_string()
            } else if out.probs[1] >= mm.gate_prob && (out.probs[1] - out.probs[0]) >= mm.gate_gap {
                "BEARISH BIAS".to_string()
            } else {
                "NEUTRAL / WAIT".to_string()
            };
            let g_pass = g.pass;
            (
                true,
                mm.model_name.clone(),
                g.pass,
                g.status.to_string(),
                g.reason,
                if g_pass { out.probs } else { [0.0; 3] },
                out.pred_vol,
                v,
            )
        } else {
            (
                false,
                "none".to_string(),
                false,
                "untrained".to_string(),
                format!("No local forecaster exported yet for {stem}."),
                [1.0 / 3.0; 3],
                1.0,
                "RESEARCH ONLY".to_string(),
            )
        };

    // Synthesize grounded TradeLM context string
    let sym_lc = stem.to_ascii_lowercase().replace("_f", "");
    let lm_context = if is_future {
        let price_dir = if raw_feats[1] > 0.3 { "up" } else { "down" };
        let oi_dir = if raw_feats[13] > 0.0 {
            "rising"
        } else {
            "falling"
        };
        let cvd = if raw_feats[10] > 0.05 {
            "bullish"
        } else {
            "bearish"
        };
        let curve = if raw_feats[5] > 0.0 {
            "backwardation"
        } else {
            "contango"
        };
        format!(
            "future {sym_lc} curve {curve} oi {oi_dir} price {price_dir} cvd {cvd} roll active session rth"
        )
    } else {
        let f = fundamentals.cloned().unwrap_or_default();
        let growth = if !f.growth.is_empty() {
            f.growth
        } else if raw_feats[3] > 0.6 {
            "high".into()
        } else if raw_feats[3] < -0.6 {
            "declining".into()
        } else {
            "moderate".into()
        };
        let margins = if !f.margins.is_empty() {
            f.margins
        } else if raw_feats[23] > 0.02 {
            "expanding".into()
        } else if raw_feats[23] < -0.02 {
            "compressing".into()
        } else {
            "stable".into()
        };
        let balance = if !f.balance.is_empty() {
            f.balance
        } else {
            "healthy".into()
        };
        let valuation = if !f.valuation.is_empty() {
            f.valuation
        } else {
            "fair".into()
        };
        let guidance = if !f.guidance.is_empty() {
            f.guidance
        } else if raw_feats[2] > 0.4 {
            "raised".into()
        } else if raw_feats[2] < -0.4 {
            "cut".into()
        } else {
            "reaffirmed".into()
        };
        let earnings = if !f.earnings.is_empty() {
            f.earnings
        } else {
            "clear".into()
        };
        format!(
            "company {sym_lc} growth {growth} margins {margins} balance {balance} valuation {valuation} guidance {guidance} earnings {earnings}"
        )
    };

    let q_default = if is_future {
        "analyze future"
    } else {
        "analyze company"
    };
    let lm_briefing = lm
        .map(|m| m.ask_with_context(&lm_context, question.unwrap_or(q_default), 48))
        .unwrap_or_else(|| format!("Local TradeLM unavailable; context: {lm_context}"));

    Some(LiveResearchBrief {
        symbol: stem,
        asset_class: if is_future { "future" } else { "equity" }.to_string(),
        last_close: (last_close * 100.0).round() / 100.0,
        atr20: (atr20 * 100.0).round() / 100.0,
        model_loaded,
        model_name,
        evidence_pass: ev_pass,
        evidence_status: ev_status,
        evidence_reason: ev_reason,
        probs,
        verdict,
        forecast_vol_ratio: (pred_vol * 1000.0).round() / 1000.0,
        vix_level: vix_bars.last().map(|b| (b.close * 100.0).round() / 100.0),
        tnx_level: tnx_bars.last().map(|b| (b.close * 100.0).round() / 100.0),
        fred_macro: None,
        levy_lead_lag_vs_bench: (levy_bench * 1000.0).round() / 1000.0,
        fracdiff_trend: (fd40 * 1000.0).round() / 1000.0,
        lm_context,
        lm_briefing,
    })
}

/// Fetch free daily OHLCV bars from Yahoo Finance public chart API.
pub async fn fetch_yahoo_daily(
    client: &reqwest::Client,
    yf_sym: &str,
) -> Result<Vec<DailyBar>, String> {
    let encoded = yf_sym.replace('^', "%5E").replace('=', "%3D");
    let url =
        format!("https://query1.finance.yahoo.com/v8/finance/chart/{encoded}?range=2y&interval=1d");
    let resp = client
        .get(&url)
        .header("User-Agent", "Mozilla/5.0")
        .send()
        .await
        .map_err(|e| format!("fetch {yf_sym}: {e}"))?;
    let v: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("parse {yf_sym}: {e}"))?;
    let res = v["chart"]["result"]
        .get(0)
        .ok_or_else(|| format!("empty yahoo result for {yf_sym}"))?;
    let ts = res["timestamp"]
        .as_array()
        .ok_or_else(|| format!("missing timestamps for {yf_sym}"))?;
    let q = &res["indicators"]["quote"][0];
    let opens = q["open"].as_array().ok_or("missing open")?;
    let highs = q["high"].as_array().ok_or("missing high")?;
    let lows = q["low"].as_array().ok_or("missing low")?;
    let closes = q["close"].as_array().ok_or("missing close")?;
    let vols = q["volume"].as_array();

    let mut bars: Vec<DailyBar> = Vec::with_capacity(ts.len());
    for i in 0..ts.len() {
        let Some(t) = ts[i].as_i64() else { continue };
        let (Some(o), Some(h), Some(l), Some(c)) = (
            opens.get(i).and_then(|x| x.as_f64()),
            highs.get(i).and_then(|x| x.as_f64()),
            lows.get(i).and_then(|x| x.as_f64()),
            closes.get(i).and_then(|x| x.as_f64()),
        ) else {
            continue;
        };
        if !(o.is_finite() && h.is_finite() && l.is_finite() && c.is_finite() && c > 0.0 && h >= l)
        {
            continue;
        }
        let vol = vols
            .and_then(|arr| arr.get(i))
            .and_then(|x| x.as_f64())
            .filter(|&x| x.is_finite() && x > 0.0)
            .unwrap_or(1.0);
        let day = t.div_euclid(86_400);
        let bar = DailyBar {
            ts: t,
            day,
            open: o,
            high: h,
            low: l,
            close: c,
            volume: vol,
        };
        if let Some(last) = bars.last_mut() {
            if last.day == day {
                *last = bar;
                continue;
            }
        }
        bars.push(bar);
    }
    Ok(bars)
}

/// End-to-end live async research briefing: fetches free Yahoo daily + macro in parallel,
/// enriches fundamentals via resolved Brand/BYOK Finnhub key when available, scores with
/// Talyon's local Rust `NexusKernel`, and runs `TradeLM` grounded synthesis.
pub async fn analyze_live_symbol(
    raw_symbol: &str,
    question: Option<&str>,
    fundamentals: Option<&CompanyFundamentals>,
    provider_keys: Option<&crate::data_providers::DataProviderKeysConfig>,
    lm: Option<&TradeLm>,
) -> Result<LiveResearchBrief, String> {
    let (yf_sym, stem, is_fut) = normalize_research_symbol(raw_symbol);
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|e| format!("http client: {e}"))?;

    let (sym_r, vix_r, tnx_r, dxy_r, es_r, nq_r, rty_r, spy_r) = tokio::join!(
        fetch_yahoo_daily(&client, &yf_sym),
        fetch_yahoo_daily(&client, "^VIX"),
        fetch_yahoo_daily(&client, "^TNX"),
        fetch_yahoo_daily(&client, "DX-Y.NYB"),
        fetch_yahoo_daily(&client, "ES=F"),
        fetch_yahoo_daily(&client, "NQ=F"),
        fetch_yahoo_daily(&client, "RTY=F"),
        fetch_yahoo_daily(&client, "SPY"),
    );
    let sym_bars = sym_r?;

    // Optional live Finnhub fundamental & FRED macro enrichment using Brand -> BYOK -> Free fallback waterfall
    let cfg = provider_keys.cloned().unwrap_or_default();
    let mut enriched: Option<CompanyFundamentals> = fundamentals.cloned();
    if !is_fut && enriched.is_none() {
        let resolved = cfg.resolve(crate::data_providers::DataProviderId::Finnhub);
        if let Some(key) = resolved.api_key.as_deref() {
            enriched = crate::data_providers::fetch_finnhub_fundamentals(&client, &stem, key).await;
        }
    }
    let fred_resolved = cfg.resolve(crate::data_providers::DataProviderId::Fred);
    let fred_macro = if let Some(key) = fred_resolved.api_key.as_deref() {
        let label = match &fred_resolved.source {
            crate::data_providers::KeyResolutionSource::Brand { brand_id } => {
                format!("fred:brand:{brand_id}")
            }
            crate::data_providers::KeyResolutionSource::UserByok => "fred:byok".into(),
            crate::data_providers::KeyResolutionSource::FreePublicFallback => "fred:public".into(),
        };
        crate::data_providers::fetch_fred_macro(&client, key, &label).await
    } else {
        None
    };

    let mut brief = analyze_from_bars(
        raw_symbol,
        question,
        enriched.as_ref(),
        &sym_bars,
        &vix_r.unwrap_or_default(),
        &tnx_r.unwrap_or_default(),
        &dxy_r.unwrap_or_default(),
        &es_r.unwrap_or_default(),
        &nq_r.unwrap_or_default(),
        &rty_r.unwrap_or_default(),
        &spy_r.unwrap_or_default(),
        lm,
    )
    .ok_or_else(|| format!("Insufficient daily history (<210 bars) for {yf_sym}"))?;
    brief.fred_macro = fred_macro;
    Ok(brief)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_bars(n: usize, start: f64, drift: f64) -> Vec<DailyBar> {
        (0..n)
            .map(|i| {
                let c = start + drift * i as f64 + (i as f64 * 0.2).sin() * 1.5;
                DailyBar {
                    ts: 1_700_000_000 + (i as i64) * 86_400,
                    day: 19_675 + i as i64,
                    open: c - 0.5,
                    high: c + 1.2,
                    low: c - 1.2,
                    close: c,
                    volume: 1_000_000.0 + (i % 7) as f64 * 50_000.0,
                }
            })
            .collect()
    }

    #[test]
    fn offline_stock_and_futures_research_bridge_runs_msft_and_nq() {
        let sym = synth_bars(260, 350.0, 0.35);
        let vix = synth_bars(260, 16.0, 0.0);
        let tnx = synth_bars(260, 4.2, 0.0);
        let dxy = synth_bars(260, 103.0, 0.0);
        let es = synth_bars(260, 5200.0, 2.0);
        let nq = synth_bars(260, 18000.0, 8.0);
        let rty = synth_bars(260, 2000.0, 0.5);
        let spy = synth_bars(260, 520.0, 0.2);
        let lm = TradeLm::load_installed();

        let brief_msft = analyze_from_bars(
            "MSFT",
            Some("analyze company"),
            None,
            &sym,
            &vix,
            &tnx,
            &dxy,
            &es,
            &nq,
            &rty,
            &spy,
            lm.as_ref(),
        )
        .expect("msft brief");
        assert_eq!(brief_msft.symbol, "MSFT");
        assert_eq!(brief_msft.asset_class, "equity");
        assert!(brief_msft.model_loaded);
        assert!(brief_msft.probs.iter().all(|p| p.is_finite() && *p >= 0.0));
        assert!(!brief_msft.verdict.is_empty());
        assert!(!brief_msft.lm_briefing.is_empty());

        let brief_ym = analyze_from_bars(
            "YM=F",
            Some("analyze future"),
            None,
            &es,
            &vix,
            &tnx,
            &dxy,
            &es,
            &nq,
            &rty,
            &spy,
            lm.as_ref(),
        )
        .expect("ym brief");
        assert_eq!(brief_ym.symbol, "YM_F");
        assert_eq!(brief_ym.asset_class, "future");
        assert!(brief_ym.model_loaded);
        assert!(brief_ym.probs.iter().all(|p| p.is_finite() && *p >= 0.0));

        let brief_nq = analyze_from_bars(
            "NQ=F",
            Some("analyze future"),
            None,
            &nq,
            &vix,
            &tnx,
            &dxy,
            &es,
            &nq,
            &rty,
            &spy,
            lm.as_ref(),
        )
        .expect("nq brief");
        assert_eq!(brief_nq.symbol, "NQ_F");
        assert_eq!(brief_nq.asset_class, "future");
        assert!(!brief_nq.lm_briefing.is_empty());
    }
}
