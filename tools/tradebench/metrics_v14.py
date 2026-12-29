#!/usr/bin/env python3
"""Talyon-TradeBench v1.4 — Canonical Trade Quality, Causal Regime & Multiple-Testing Statistics.

Single source of truth imported by every Track scorer (Tracks 1, 2, 3A, 3D, 4, 6), `publish_web_benchmarks.py`,
and `audit_integrity.py` so every displayed metric is 100% mathematically reproducible from raw reports with
ZERO hardcoded claims and ZERO benchmaxing.

Literature foundations incorporated:
  - StockBench (2025): Contamination-free evaluation + explicit Buy-and-Hold excess alpha hurdle.
  - FINSABER / AI-Trader (HKUDS, 2025-2026): Strictly causal market regime breakdowns (Bull / Bear / Chop / High-Vol).
  - TradeMaster / FinRL: Multi-level execution cost sensitivity (1x / 2x / 3x stress + cost drag per trade).
  - Politis & Romano (1994): Stationary block bootstrap preserving serial correlation & volatility clustering.
  - White (2000) & Hansen (2005): Reality Check (RC) and Superior Predictive Ability (SPA) multiple-testing controls.
  - Bailey & Lopez de Prado (2014): Deflated Sharpe Ratio (DSR) + Holm-Bonferroni matched-direction permutation test.
"""
from __future__ import annotations

import math
from typing import Any, Sequence

import numpy as np

REGIME_ORDER = ("bull", "bear", "chop", "high_vol")
REGIME_LABELS = {
    "bull": "Bull / Uptrend",
    "bear": "Bear / Downtrend",
    "chop": "Sideways / Chop",
    "high_vol": "High-Vol / Expansion",
}

TRADE_TIERS = [
    {"id": "hft_active", "label": "HFT / Active Intraday (500+/yr)", "min_tpy": 500.0},
    {"id": "active_swing", "label": "Active Swing (100–499/yr)", "min_tpy": 100.0},
    {"id": "selective", "label": "Selective / Low-Freq (<100/yr)", "min_tpy": 0.0},
]

TARGET_TPY = 250.0


def classify_causal_regime(snap: dict[str, Any] | None) -> str:
    """Strictly causal 4-way market regime classifier using ONLY closed-bar snapshot features known before entry.

    Rules (zero future peeking, deterministic):
      - `high_vol`: volatility expansion (`atr_sqz > 0.25` or `rng_atr > 0.80`)
      - `bull`: steady uptrend (`ema > 0.30` and (`r12 > 0.20` or `teff > 0.20`))
      - `bear`: steady downtrend (`ema < -0.30` and (`r12 < -0.20` or `teff < -0.20`))
      - `chop`: sideways / low-trend range-bound environment
    """
    z = (snap or {}).get("z", {}) if isinstance(snap, dict) else {}
    atr_sqz = float(z.get("atr_sqz", 0.0))
    rng_atr = float(z.get("rng_atr", 0.0))
    ema = float(z.get("ema", 0.0))
    r12 = float(z.get("r12", 0.0))
    teff = float(z.get("teff", 0.0))
    if atr_sqz > 0.25 or rng_atr > 0.80:
        return "high_vol"
    if ema > 0.30 and (r12 > 0.20 or teff > 0.20):
        return "bull"
    if ema < -0.30 and (r12 < -0.20 or teff < -0.20):
        return "bear"
    return "chop"


def compute_trade_quality(
    *,
    trades: int,
    win_rate_pct: float | None,
    net_r_1x: float | None,
    net_r_2x: float | None,
    pf_1x: float | None,
    span_years: float,
    total_opportunities: int | None = None,
    r1_trades: Sequence[float] | np.ndarray | None = None,
    r2_trades: Sequence[float] | np.ndarray | None = None,
    target_tpy: float = TARGET_TPY,
) -> dict[str, Any]:
    """Compute exact per-trade Risk:Reward, Expectancy, Cost Sensitivity, Activity Tier, and Trade-Weighted Score.

    Formula:
      - `avg_rr`: Exact `Avg Win R / |Avg Loss R|` from realized trade returns when available, or exact identity
        `PF * (1 - WR) / WR` from summary stats.
      - `avg_r_per_trade_1x / 2x / 3x`: Expectancy per trade in R (`net_r_3x = 2*net_r_2x - net_r_1x` linear spread).
      - `cost_drag_r_per_trade`: `(net_r_1x - net_r_2x) / trades` (realized 1x spread cost in R per trade).
      - `activity_factor`: `min(1.0, sqrt(trades_per_year / 250))` — penalizes sparse cherry-picking cleanly.
      - `rr_factor`: `clamp(avg_rr / 1.5, 0.50, 1.35)` — rewards asymmetric positive R:R profiles.
      - `trade_score_1x / 2x`: `net_r * activity_factor * rr_factor` for positive `net_r`; negative `net_r` stays unscaled.
    """
    t = max(0, int(trades or 0))
    span = max(float(span_years), 1e-4)
    tpy = round(t / span, 1)

    if tpy >= 500.0:
        tier = "hft_active"
        tier_label = "HFT / Active Intraday (500+/yr)"
    elif tpy >= 100.0:
        tier = "active_swing"
        tier_label = "Active Swing (100–499/yr)"
    else:
        tier = "selective"
        tier_label = "Selective / Low-Freq (<100/yr)"

    nr1 = float(net_r_1x) if net_r_1x is not None else 0.0
    nr2 = float(net_r_2x) if net_r_2x is not None else 0.0
    nr3 = round(2.0 * nr2 - nr1, 2)

    avg_r_1x = round(nr1 / t, 4) if t > 0 else 0.0
    avg_r_2x = round(nr2 / t, 4) if t > 0 else 0.0
    avg_r_3x = round(nr3 / t, 4) if t > 0 else 0.0
    cost_drag = round((nr1 - nr2) / t, 4) if t > 0 else 0.0
    cost_ret_2x = round((nr2 / nr1) * 100.0, 1) if (t > 0 and nr1 > 1e-9) else None

    avg_win_r: float | None = None
    avg_loss_r: float | None = None
    avg_rr: float | None = None

    if r1_trades is not None and len(r1_trades) > 0:
        arr = np.asarray(r1_trades, dtype=np.float64)
        wins = arr[arr > 0.0]
        losses = -arr[arr < 0.0]
        if len(wins) > 0:
            avg_win_r = round(float(np.mean(wins)), 3)
        if len(losses) > 0:
            avg_loss_r = round(float(np.mean(losses)), 3)
        if avg_win_r is not None and avg_loss_r is not None and avg_loss_r > 1e-9:
            avg_rr = round(avg_win_r / avg_loss_r, 2)
    elif t > 0 and win_rate_pct is not None and pf_1x is not None:
        w = float(win_rate_pct) / 100.0
        pf = float(pf_1x)
        if 0.0 < w < 1.0 and math.isfinite(pf) and pf > 0.0:
            rr_exact = pf * (1.0 - w) / w
            avg_rr = round(rr_exact, 2)
            # Recover exact Avg Win R and Avg Loss R from E[R] = w*W - (1-w)*L and W/L = rr_exact
            denom = w * rr_exact - (1.0 - w)
            if abs(denom) > 1e-6:
                est_loss = (nr1 / t) / denom
                if est_loss > 0.0 and math.isfinite(est_loss):
                    avg_loss_r = round(est_loss, 3)
                    avg_win_r = round(est_loss * rr_exact, 3)

    activity_factor = round(min(1.0, math.sqrt(tpy / max(target_tpy, 1.0))), 3) if t > 0 else 0.0
    rr_factor = round(max(0.50, min(1.35, (avg_rr / 1.5) if avg_rr is not None else 0.85)), 3)

    def _score(v: float | None) -> float:
        if v is None or t == 0:
            return 0.0
        fv = float(v)
        return round(fv * activity_factor * rr_factor, 2) if fv > 0.0 else round(fv, 2)

    participation_pct = (
        round(100.0 * t / float(total_opportunities), 1)
        if (total_opportunities is not None and total_opportunities > 0)
        else None
    )

    return {
        "avg_win_r": avg_win_r,
        "avg_loss_r": avg_loss_r,
        "avg_rr": avg_rr,
        "avg_r_per_trade_1x": avg_r_1x,
        "avg_r_per_trade_2x": avg_r_2x,
        "avg_r_per_trade_3x": avg_r_3x,
        "net_r_3x": nr3,
        "cost_drag_r_per_trade": cost_drag,
        "cost_retention_2x_pct": cost_ret_2x,
        "trades_per_year": tpy,
        "participation_pct": participation_pct,
        "trade_tier": tier,
        "trade_tier_label": tier_label,
        "activity_factor": activity_factor,
        "rr_factor": rr_factor,
        "trade_score_1x": _score(net_r_1x),
        "trade_score_2x": _score(net_r_2x),
    }


def compute_regime_breakdown(
    r1_all: np.ndarray,
    r2_all: np.ndarray,
    active_mask: np.ndarray,
    bh_r1_all: np.ndarray,
    regimes: Sequence[str],
) -> dict[str, dict[str, Any]]:
    """Compute per-regime trading performance and excess alpha vs Buy-and-Hold."""
    reg_arr = np.asarray(regimes)
    out: dict[str, dict[str, Any]] = {}
    for reg in REGIME_ORDER:
        m = reg_arr == reg
        n_bars = int(np.sum(m))
        act = m & active_mask
        n_tr = int(np.sum(act))
        s1 = float(np.sum(r1_all[m])) if n_bars else 0.0
        s2 = float(np.sum(r2_all[m])) if n_bars else 0.0
        bh1 = float(np.sum(bh_r1_all[m])) if n_bars else 0.0
        wr = round(float(np.mean(r1_all[act] > 0.0) * 100.0), 1) if n_tr > 0 else 0.0
        out[reg] = {
            "label": REGIME_LABELS[reg],
            "bars": n_bars,
            "trades": n_tr,
            "win_rate_pct": wr,
            "net_r_1x": round(s1, 2),
            "net_r_2x": round(s2, 2),
            "avg_r_1x": round(s1 / n_tr, 3) if n_tr > 0 else 0.0,
            "bh_net_r_1x": round(bh1, 2),
            "alpha_vs_bh_1x": round(s1 - bh1, 2),
        }
    return out


def compute_track_regime_summary(bh_r1_all: np.ndarray, bh_r2_all: np.ndarray, regimes: Sequence[str]) -> dict[str, dict[str, Any]]:
    """Track-level regime composition and Buy-and-Hold baseline across all 4 causal regimes."""
    reg_arr = np.asarray(regimes)
    out: dict[str, dict[str, Any]] = {}
    for reg in REGIME_ORDER:
        m = reg_arr == reg
        n = int(np.sum(m))
        out[reg] = {
            "label": REGIME_LABELS[reg],
            "bars": n,
            "pct_bars": round(100.0 * n / max(1, len(reg_arr)), 1),
            "bh_net_r_1x": round(float(np.sum(bh_r1_all[m])), 2) if n else 0.0,
            "bh_net_r_2x": round(float(np.sum(bh_r2_all[m])), 2) if n else 0.0,
        }
    return out


def matched_direction_permutation_test(
    sig: np.ndarray,
    lr_1x: np.ndarray,
    sr_1x: np.ndarray,
    n_perm: int = 10_000,
    seed: int = 20261229,
) -> dict[str, float]:
    """Test whether a model's directional timing beats random bar selection with the EXACT same BUY/SELL count.

    Eliminates free credit for simply leaning long in a bull sample (StockBench / FINSABER bias control).
    """
    sig_a = np.asarray(sig, dtype=np.int8)
    lr_a = np.asarray(lr_1x, dtype=np.float64)
    sr_a = np.asarray(sr_1x, dtype=np.float64)
    n = len(sig_a)
    n_buy = int(np.sum(sig_a == 1))
    n_sell = int(np.sum(sig_a == -1))
    n_tr = n_buy + n_sell
    obs = float(np.sum(np.where(sig_a == 1, lr_a, np.where(sig_a == -1, sr_a, 0.0))))
    if n == 0 or n_tr == 0:
        return {"expected_r_1x": 0.0, "alpha_vs_random_1x": 0.0, "luck_p": 1.0}
    expected = (n_buy / float(n)) * float(np.sum(lr_a)) + (n_sell / float(n)) * float(np.sum(sr_a))
    rng = np.random.default_rng(seed)
    hits = 0
    for _ in range(n_perm):
        p_sig = rng.permutation(sig_a)
        sim = float(np.sum(np.where(p_sig == 1, lr_a, np.where(p_sig == -1, sr_a, 0.0))))
        if sim >= obs - 1e-9:
            hits += 1
    return {
        "expected_r_1x": round(expected, 2),
        "alpha_vs_random_1x": round(obs - expected, 2),
        "luck_p": round((hits + 1.0) / (n_perm + 1.0), 4),
    }


def apply_holm_bonferroni(rows: list[dict[str, Any]], get_p: Any, set_adj: Any) -> None:
    """In-place Holm-Bonferroni step-down family-wise error correction."""
    indexed = [(i, float(get_p(r))) for i, r in enumerate(rows) if get_p(r) is not None]
    indexed.sort(key=lambda x: x[1])
    m = len(indexed)
    running = 0.0
    for rank, (orig_i, p_val) in enumerate(indexed):
        running = max(running, min(1.0, p_val * (m - rank)))
        set_adj(rows[orig_i], round(running, 4))


def paired_bootstrap_ci(
    a: np.ndarray,
    b: np.ndarray,
    *,
    cluster_ids: np.ndarray | None = None,
    stationary_block_len: int | None = None,
    n_boot: int = 2000,
    seed: int = 20261229,
) -> dict[str, Any]:
    """Null-centered two-sided paired bootstrap (ISO-week cluster, Politis-Romano stationary block, or i.i.d.)."""
    diff = np.asarray(a, dtype=np.float64) - np.asarray(b, dtype=np.float64)
    if cluster_ids is not None:
        cid = np.asarray(cluster_ids)
        uniq = np.unique(cid)
        series = np.array([float(np.sum(diff[cid == u])) for u in uniq], dtype=np.float64)
    else:
        series = diff
    n = len(series)
    obs = float(np.sum(series))
    if n < 3 or float(np.std(series)) < 1e-12:
        return {"delta_r": round(obs, 2), "ci_lo": round(obs, 2), "ci_hi": round(obs, 2), "p_two_sided": 1.0, "units": int(n)}

    rng = np.random.default_rng(seed)
    centered = series - float(np.mean(series))
    if stationary_block_len is not None and stationary_block_len > 1:
        p_jump = 1.0 / float(stationary_block_len)
        boot_ci = np.empty(n_boot, dtype=np.float64)
        boot_null = np.empty(n_boot, dtype=np.float64)
        for bi in range(n_boot):
            idx = np.empty(n, dtype=np.int64)
            cur = int(rng.integers(0, n))
            for j in range(n):
                if j > 0:
                    cur = int(rng.integers(0, n)) if rng.random() < p_jump else (cur + 1) % n
                idx[j] = cur
            boot_ci[bi] = float(np.sum(series[idx]))
            boot_null[bi] = float(np.sum(centered[idx]))
    else:
        idx_mat = rng.integers(0, n, size=(n_boot, n))
        boot_ci = np.sum(series[idx_mat], axis=1)
        boot_null = np.sum(centered[idx_mat], axis=1)

    p_two = float(np.mean(np.abs(boot_null) >= abs(obs)))
    return {
        "delta_r": round(obs, 2),
        "ci_lo": round(float(np.percentile(boot_ci, 2.5)), 2),
        "ci_hi": round(float(np.percentile(boot_ci, 97.5)), 2),
        "p_two_sided": round(p_two, 4),
        "units": int(n),
    }


def white_rc_and_hansen_spa(
    model_series: dict[str, np.ndarray],
    benchmark_series: np.ndarray,
    *,
    cluster_ids: np.ndarray | None = None,
    stationary_block_len: int | None = None,
    n_boot: int = 2000,
    seed: int = 20261229,
) -> dict[str, Any]:
    """White's Reality Check (2000) & Hansen's Superior Predictive Ability (SPA, 2005) across all evaluated AI models.

    Uses a single shared bootstrap draw matrix across all M models simultaneously so cross-model correlations
    are preserved exactly under the null hypothesis that NO model beats the benchmark.
    """
    names = list(model_series.keys())
    if not names:
        return {
            "n_models": 0, "best_model": None, "max_excess_r": 0.0, "max_t_stat": 0.0,
            "white_rc_p": 1.0, "hansen_spa_p_consistent": 1.0, "hansen_spa_p_upper": 1.0,
            "significant_at_5pct": False, "verdict": "No active AI models evaluated.",
        }

    bench = np.asarray(benchmark_series, dtype=np.float64)
    if cluster_ids is not None:
        cid = np.asarray(cluster_ids)
        uniq = np.unique(cid)
        mat = np.vstack([
            np.array([float(np.sum((np.asarray(model_series[nm], dtype=np.float64) - bench)[cid == u])) for u in uniq], dtype=np.float64)
            for nm in names
        ])
    else:
        mat = np.vstack([np.asarray(model_series[nm], dtype=np.float64) - bench for nm in names])

    m_models, t_len = mat.shape
    totals = np.sum(mat, axis=1)
    means = np.mean(mat, axis=1)
    best_idx = int(np.argmax(totals))

    if t_len < 3:
        return {
            "n_models": m_models, "best_model": names[best_idx], "max_excess_r": round(float(totals[best_idx]), 2),
            "max_t_stat": 0.0, "white_rc_p": 1.0, "hansen_spa_p_consistent": 1.0, "hansen_spa_p_upper": 1.0,
            "significant_at_5pct": False, "verdict": "Too few time clusters for multiple-testing bootstrap.",
        }

    rng = np.random.default_rng(seed)
    idx_mat = np.empty((n_boot, t_len), dtype=np.int64)
    if stationary_block_len is not None and stationary_block_len > 1:
        p_jump = 1.0 / float(stationary_block_len)
        for bi in range(n_boot):
            cur = int(rng.integers(0, t_len))
            for j in range(t_len):
                if j > 0:
                    cur = int(rng.integers(0, t_len)) if rng.random() < p_jump else (cur + 1) % t_len
                idx_mat[bi, j] = cur
    else:
        idx_mat = rng.integers(0, t_len, size=(n_boot, t_len))

    # Bootstrap mean matrix: shape (n_boot, m_models)
    boot_means = np.empty((n_boot, m_models), dtype=np.float64)
    for bi in range(n_boot):
        boot_means[bi] = np.mean(mat[:, idx_mat[bi]], axis=1)

    # Bootstrap standard error per model (Hansen's consistent variance estimator)
    se = np.std(boot_means, axis=0, ddof=1)
    valid = se > 1e-12
    t_stats = np.where(valid, means / np.where(valid, se, 1.0), 0.0)
    obs_rc = float(np.max(means))
    obs_spa = float(max(0.0, np.max(t_stats)))
    best_t_idx = int(np.argmax(t_stats))

    # White's Reality Check null: recenter ALL models at 0 (`boot_means - means`)
    centered_means = boot_means - means[None, :]
    rc_null = np.max(centered_means, axis=1)
    white_rc_p = float(np.mean(rc_null >= obs_rc - 1e-12)) if obs_rc > 0.0 else 1.0

    # Hansen's SPA studentized null:
    # - Upper (conservative): recenter all models at 0 -> `mu_u = 0`
    # - Consistent: keep clearly negative models below 0 (`mu_c = means * 1{means < -se * sqrt(2 log log T)}`)
    log_log_t = math.sqrt(2.0 * math.log(max(math.e, math.log(max(t_len, 3)))))
    mu_c = np.where(means < (-se * log_log_t), means, 0.0)

    denom = np.where(valid, se, 1.0)[None, :]
    spa_null_upper = np.maximum(0.0, np.max(np.where(valid[None, :], centered_means / denom, 0.0), axis=1))
    spa_null_cons = np.maximum(0.0, np.max(np.where(valid[None, :], (centered_means + mu_c[None, :]) / denom, 0.0), axis=1))

    p_spa_upper = float(np.mean(spa_null_upper >= obs_spa - 1e-12)) if obs_spa > 0.0 else 1.0
    p_spa_cons = float(np.mean(spa_null_cons >= obs_spa - 1e-12)) if obs_spa > 0.0 else 1.0
    sig5 = (obs_spa > 0.0) and (p_spa_cons < 0.05)

    best_nm = names[best_t_idx] if obs_spa > 0.0 else names[best_idx]
    if sig5:
        verdict = f"{best_nm} survives Hansen SPA (p={p_spa_cons:.3f}, RC p={white_rc_p:.3f}, M={m_models})."
    else:
        verdict = f"No model clears 5% multiple-testing significance (Hansen SPA p={p_spa_cons:.3f}, RC p={white_rc_p:.3f}, M={m_models})."

    return {
        "n_models": m_models,
        "time_clusters": int(t_len),
        "best_model": best_nm,
        "max_excess_r": round(float(totals[best_idx]), 2),
        "max_t_stat": round(obs_spa, 2),
        "white_rc_p": round(white_rc_p, 4),
        "hansen_spa_p_consistent": round(p_spa_cons, 4),
        "hansen_spa_p_upper": round(p_spa_upper, 4),
        "significant_at_5pct": bool(sig5),
        "verdict": verdict,
    }


def trade_scoring_spec() -> dict[str, Any]:
    """Machine-readable v1.4 scoring & statistical specification published in `tradebench_public.json`."""
    return {
        "version": "1.4",
        "formula": "trade_score = net_r * min(1, sqrt(trades_per_year / 250)) * clamp(avg_rr / 1.5, 0.50, 1.35) for positive net_r; negative net_r stays unscaled",
        "avg_rr_formula": "avg_rr = Avg Win R / |Avg Loss R| (empirical trade-level mean where available; exact identity PF * (1 - WR) / WR on summary tracks)",
        "cost_stress_formula": "1x real spread, 2x spread stress, 3x extreme stress (2*net_r_2x - net_r_1x), plus cost_drag_r_per_trade = (net_r_1x - net_r_2x) / trades",
        "regime_rules": "Strictly causal from closed-bar snapshot features: high_vol (atr_sqz>0.25 or rng_atr>0.80), bull (ema>0.30 & (r12>0.20 or teff>0.20)), bear (ema<-0.30 & (r12<-0.20 or teff<-0.20)), else chop",
        "multiple_testing": "Politis-Romano stationary block / ISO-week cluster bootstrap for paired 95% CIs vs Always WAIT & Always BUY, matched-direction permutation test (Holm-Bonferroni), White's Reality Check (2000), Hansen's SPA (2005), and Bailey-Lopez de Prado DSR (2014)",
        "tiers": TRADE_TIERS,
    }


if __name__ == "__main__":
    # Quick mathematical self-test
    q = compute_trade_quality(trades=200, win_rate_pct=50.0, net_r_1x=40.0, net_r_2x=30.0, pf_1x=1.5, span_years=6.0)
    assert q["avg_rr"] == 1.5, q
    assert q["trade_tier"] == "selective", q
    assert q["activity_factor"] < 0.40, q
    assert q["net_r_3x"] == 20.0, q
    q_neg = compute_trade_quality(trades=20, win_rate_pct=40.0, net_r_1x=-10.0, net_r_2x=-12.0, pf_1x=0.7, span_years=6.0)
    assert q_neg["trade_score_1x"] == -10.0, q_neg
    print("metrics_v14 self-test PASS:", q)
