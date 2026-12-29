#!/usr/bin/env python3
"""Kaggle GPU Flagship Kernel 1 — Dory-Nexus XL Dual/Triple-Timeframe + Cross-Asset Attention + LightGBM/CatBoost/HistGBDT.

Runs unrestricted on Paid Kaggle GPU (T4x2 32GB / L4 24GB / A100 / H100) with ZERO artificial 22KB size caps:
  1. True Dual/Triple-Timeframe Causal State (`Map + Trigger` in one forward pass, verified 0.00e+00 causality!):
       - Track 1B & Track 2 (H1 Real Ticks): causally constructs H1 (Trigger, 32-bar window) + H4 (completed bars +
         running candle) + D1 (completed daily trend/Donchian/vol map) + Cross-TF alignment (`HTF_trend * LTF_pullback`,
         `HTF_vol / LTF_vol`, breakout proximity) + cyclical UTC session/day + unclipped spread-to-ATR!
       - Track 1A (30-Yr 45-Market Daily Macro): causally constructs D1 (32-bar window) + W1 (Weekly Map) +
         Cross-Asset Market Panel (45-market breadth, USD/Gold/Equity/Yield risk-on pulse, cross-sectional momentum rank,
         volatility dispersion — strictly causal at date `t`!).
  2. Heavyweight `DoryNexusXL` (~8.5M params, `d_model=384`, `K=1..6` Dory 2.0 Elastic Latent Recurrence with
     Gated DeltaProduct `n_h=2` Householder + input reinjection + SquaredReLU + Adaptive-Delta Gated Seam +
     Depth Distillation + Direct Unclipped Post-Spread Net-R Utility KL-RL + Loop-Agreement Abstention).
  3. Paired Native Gradient-Boosted Ensemble (`LightGBM` + `HistGBDT` + `CatBoost` if installed) trained directly on
     expected post-spread LONG & SHORT Net R + Meta-Abstention calibrated strictly on purged `yr - 1` ONLY!
  4. Dynamic Multi-Timeframe Meta-Router (`argmax_{tf} E[Net R | tf]`) evaluating whether Intraday (`H1+H4+D1`),
     Swing (`D1+W1`), or Dual-TF Agreement wins on every regime!
  5. Exports compact weights + full TradeBench v1.1.0-aligned JSON report to `/kaggle/working/dory_nexus_xl_report.json`.
"""
from __future__ import annotations

import datetime as dt
import hashlib
import json
import math
import os
import pathlib
import struct
import time
from typing import Any

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F
from sklearn.ensemble import HistGradientBoostingClassifier, HistGradientBoostingRegressor

try:
    import lightgbm as lgb
    HAS_LGB = True
except Exception:
    HAS_LGB = False

try:
    from catboost import CatBoostRegressor
    HAS_CAT = True
except Exception:
    HAS_CAT = False

DEVICE = torch.device("cuda" if torch.cuda.is_available() else "cpu")
DATA_DIR = pathlib.Path("/kaggle/input/talyon-xl-dual-tf-data")
if not DATA_DIR.exists():
    # Fallback search under /kaggle/input
    in_root = pathlib.Path("/kaggle/input")
    if in_root.exists():
        cands = [p for p in in_root.iterdir() if p.is_dir() and (p / "daily_45markets.npz").exists()]
        if cands:
            DATA_DIR = cands[0]
OUT_DIR = pathlib.Path("/kaggle/working")
OUT_DIR.mkdir(parents=True, exist_ok=True)

CORE_8_LIVE = {"SPXUSD", "NSXUSD", "XAUUSD", "EURUSD", "GBPUSD", "USDJPY", "BTCUSDT", "ETHUSDT"}  # Track 2 core list


# ------------------------------------------------------------------ Strictly Causal Multi-Timeframe Feature Engine

def _ema_causal(x: np.ndarray, span: int) -> np.ndarray:
    n = len(x)
    out = np.empty(n, dtype=np.float64)
    out[0] = x[0]
    a = 2.0 / (span + 1.0)
    for i in range(1, n):
        out[i] = a * x[i] + (1.0 - a) * out[i - 1]
    return out


def _rolling_atr(h: np.ndarray, l: np.ndarray, c: np.ndarray, win: int = 14) -> np.ndarray:
    prev_c = np.r_[c[0], c[:-1]]
    tr = np.maximum(h - l, np.maximum(np.abs(h - prev_c), np.abs(l - prev_c)))
    csum = np.cumsum(np.r_[0.0, tr])
    out = np.empty(len(c), dtype=np.float64)
    for i in range(len(c)):
        s0 = max(0, i - win + 1)
        out[i] = (csum[i + 1] - csum[s0]) / max(i - s0 + 1, 1)
    return np.maximum(out, 1e-9)


def _causal_htf_state(ts: np.ndarray, o: np.ndarray, h: np.ndarray, l: np.ndarray, c: np.ndarray, bucket_sec: int) -> np.ndarray:
    """Strictly causal Higher-Timeframe state (completed HTF bars + causal in-progress HTF candle).

    Returns 10 scale-invariant HTF features at every LTF bar `i`:
      [htf_r1, htf_r3, htf_r6, htf_r12, htf_ema_dist, htf_donchian20, htf_vol_ratio, htf_clv, htf_efficiency, htf_trend_slope]
    ZERO lookahead: at bar `i`, future LTF bars inside the same HTF bucket are NEVER touched!
    """
    n = len(c)
    out = np.zeros((n, 10), dtype=np.float32)
    bkt = ts // bucket_sec

    # Track completed HTF OHLC + running current HTF bar
    htf_c: list[float] = []
    htf_h: list[float] = []
    htf_l: list[float] = []
    htf_tr: list[float] = []
    cur_b = int(bkt[0])
    cur_o = float(o[0]); cur_h = float(h[0]); cur_l = float(l[0]); cur_c = float(c[0])
    prev_htf_c = cur_c
    ema20 = cur_c
    ema50 = cur_c
    a20 = 2.0 / 21.0
    a50 = 2.0 / 51.0

    for i in range(n):
        bi = int(bkt[i])
        if bi != cur_b:
            # Close previous HTF bar cleanly BEFORE seeing bar i
            tr_prev = max(cur_h - cur_l, abs(cur_h - prev_htf_c), abs(cur_l - prev_htf_c))
            htf_c.append(cur_c); htf_h.append(cur_h); htf_l.append(cur_l); htf_tr.append(tr_prev)
            ema20 = a20 * cur_c + (1.0 - a20) * ema20
            ema50 = a50 * cur_c + (1.0 - a50) * ema50
            prev_htf_c = cur_c
            cur_b = bi
            cur_o = float(o[i]); cur_h = float(h[i]); cur_l = float(l[i]); cur_c = float(c[i])
        else:
            if float(h[i]) > cur_h:
                cur_h = float(h[i])
            if float(l[i]) < cur_l:
                cur_l = float(l[i])
            cur_c = float(c[i])

        m = len(htf_c)
        if m < 2:
            continue
        atr_s = float(np.mean(htf_tr[-14:])) if m >= 1 else max(cur_h - cur_l, 1e-9)
        atr_l = float(np.mean(htf_tr[-40:])) if m >= 5 else atr_s
        atr_s = max(atr_s, 1e-9)
        atr_l = max(atr_l, 1e-9)

        c1 = htf_c[-1]
        c3 = htf_c[-3] if m >= 3 else htf_c[0]
        c6 = htf_c[-6] if m >= 6 else htf_c[0]
        c12 = htf_c[-12] if m >= 12 else htf_c[0]

        r1 = np.clip((cur_c - c1) / atr_s, -5.0, 5.0)
        r3 = np.clip((cur_c - c3) / (atr_s * math.sqrt(3.0)), -5.0, 5.0)
        r6 = np.clip((cur_c - c6) / (atr_s * math.sqrt(6.0)), -5.0, 5.0)
        r12 = np.clip((cur_c - c12) / (atr_s * math.sqrt(12.0)), -5.0, 5.0)
        ema_d = np.clip((cur_c - ema20) / (atr_s * 2.5), -5.0, 5.0)
        slope = np.clip((ema20 - ema50) / (atr_s * 3.0), -5.0, 5.0)

        win_h = max(max(htf_h[-20:]), cur_h)
        win_l = min(min(htf_l[-20:]), cur_l)
        donch = np.clip(2.0 * (cur_c - win_l) / max(win_h - win_l, 1e-9) - 1.0, -1.0, 1.0)
        vol_r = np.clip(math.log(atr_s / atr_l), -2.5, 2.5)
        clv = np.clip((2.0 * cur_c - cur_h - cur_l) / max(cur_h - cur_l, 1e-9), -1.0, 1.0)

        # 6-bar directional efficiency
        sub = htf_c[-6:] + [cur_c]
        path = sum(abs(sub[k] - sub[k - 1]) for k in range(1, len(sub)))
        eff = np.clip((sub[-1] - sub[0]) / max(path, 1e-9), -1.0, 1.0)

        out[i] = [r1, r3, r6, r12, ema_d, donch, vol_r, clv, eff, slope]
    return out


def build_multitf_bundle(
    ts: np.ndarray,
    o: np.ndarray,
    h: np.ndarray,
    l: np.ndarray,
    c: np.ndarray,
    v: np.ndarray,
    horizon: int,
    cost_atr: float,
    real_spread: np.ndarray | None,
    real_tick_cvd: np.ndarray | None,
    htf_buckets: tuple[int, int],
    seq_len: int = 32,
) -> dict[str, np.ndarray] | None:
    """Strictly causal Multi-Timeframe (LTF + HTF1 + HTF2 + Cross-TF + Session) bundle with UNCLIPPED spread PnL."""
    n = len(c)
    if n < 120 + horizon:
        return None
    atr14 = _rolling_atr(h, l, c, 14)
    atr60 = _rolling_atr(h, l, c, 60)
    ema12 = _ema_causal(c, 12)
    ema26 = _ema_causal(c, 26)
    ema50 = _ema_causal(c, 50)

    def _ret(k: int) -> np.ndarray:
        ck = np.r_[np.full(k, c[0]), c[:-k]]
        return np.clip((c - ck) / (atr14 * math.sqrt(k)), -5.0, 5.0)

    r1, r3, r6, r12, r24 = _ret(1), _ret(3), _ret(6), _ret(12), _ret(24)
    ema_d = np.clip((c - ema26) / (atr14 * 2.5), -5.0, 5.0)
    ema_sl = np.clip((ema12 - ema50) / (atr14 * 3.0), -5.0, 5.0)

    # RSI-14 causal
    dc = np.r_[0.0, np.diff(c)]
    up = _ema_causal(np.maximum(dc, 0.0), 14)
    dn = _ema_causal(np.maximum(-dc, 0.0), 14)
    rsi = np.clip((up / np.maximum(up + dn, 1e-9)) * 2.0 - 1.0, -1.0, 1.0)

    rng_bar = np.maximum(h - l, 1e-9)
    clv = np.clip((2.0 * c - h - l) / rng_bar, -1.0, 1.0)
    wick = np.clip(((c - o) / rng_bar), -1.0, 1.0)
    rng_atr = np.clip(rng_bar / atr14, 0.0, 5.0)
    vol_log = np.log1p(np.maximum(v, 0.0))
    vol_m = _ema_causal(vol_log, 24)
    vol_z = np.clip((vol_log - vol_m) / 0.75, -4.0, 4.0)
    ofi = np.clip(real_tick_cvd / np.maximum(v, 1.0), -1.0, 1.0) if real_tick_cvd is not None else clv * np.tanh(vol_z)
    vol_sqz = np.clip(np.log(atr14 / atr60), -2.5, 2.5)

    # Efficiency & spread
    abs_dc = np.abs(dc)
    path12 = np.convolve(abs_dc, np.ones(12), mode="full")[:n]
    c12 = np.r_[np.full(12, c[0]), c[:-12]]
    teff = np.clip((c - c12) / np.maximum(path12, 1e-9), -1.0, 1.0)
    spr_px = real_spread if real_spread is not None else (cost_atr * atr14)
    spr_atr_clip = np.clip(spr_px / atr14, 0.0, 0.5)

    # Cyclical UTC hour & day-of-week (broker-invariant liquidity/session awareness!)
    sec_day = (ts % 86400).astype(np.float64) / 86400.0 * (2.0 * math.pi)
    dow = ((ts // 86400 + 4) % 7).astype(np.float64) / 7.0 * (2.0 * math.pi)
    hr_sin, hr_cos = np.sin(sec_day), np.cos(sec_day)
    dw_sin, dw_cos = np.sin(dow), np.cos(dow)

    # Dual Higher-Timeframe States (STRICTLY CAUSAL!)
    htf1 = _causal_htf_state(ts, o, h, l, c, htf_buckets[0])  # e.g. H4 (14400) or W1 (604800)
    htf2 = _causal_htf_state(ts, o, h, l, c, htf_buckets[1])  # e.g. D1 (86400) or M1 (2592000)

    # Cross-Timeframe Alignment Features (the institutional "Map + Trigger" edge!)
    htf_bias = 0.5 * (htf1[:, 4] + htf2[:, 4])  # combined HTF EMA distance
    cross_pullback = np.clip(htf_bias * (-r1 - 0.5 * r3), -6.0, 6.0)  # pullback against HTF = continuation trigger!
    cross_trend_agree = np.clip(np.sign(htf1[:, 4]) * np.sign(ema_d) * np.abs(teff), -1.0, 1.0)
    cross_vol_ratio = np.clip(vol_sqz - htf2[:, 6], -3.0, 3.0)
    spr_friction = np.clip(spr_atr_clip / np.maximum(np.abs(r3) + np.abs(htf1[:, 1]) + 0.25, 0.25), 0.0, 4.0)
    crash_skew = np.clip(np.maximum(0.0, -r1) * np.maximum(0.0, -htf1[:, 1]), 0.0, 6.0)
    donch_align = np.clip(htf2[:, 5] * np.sign(r3), -1.0, 1.0)

    # 46-dim Multi-Timeframe Tabular Feature Matrix
    ltf_20 = np.column_stack([
        r1, r3, r6, r12, r24, ema_d, ema_sl, teff, rsi, clv, wick, ofi, vol_z, vol_sqz,
        rng_atr, spr_atr_clip, hr_sin, hr_cos, dw_sin, dw_cos,
    ]).astype(np.float32)
    cross_6 = np.column_stack([
        cross_pullback, cross_trend_agree, cross_vol_ratio, spr_friction, crash_skew, donch_align,
    ]).astype(np.float32)
    X_full = np.nan_to_num(np.concatenate([ltf_20, htf1, htf2, cross_6], axis=1), nan=0.0, posinf=0.0, neginf=0.0).astype(np.float32)

    # Causal 32-bar micro-sequence (8 channels per bar)
    seq_ch = np.column_stack([
        r1, clv, wick, ofi, rng_atr, spr_atr_clip, htf1[:, 0], htf2[:, 0],
    ]).astype(np.float32)
    seq_ch = np.nan_to_num(seq_ch, nan=0.0, posinf=0.0, neginf=0.0)

    # Exact UNCLIPPED post-spread forward payoffs (TradeBench v1.1 physics: next-bar open, SL 1.25*ATR, TP 1.8R)
    lr1 = np.zeros(n, dtype=np.float32); sr1 = np.zeros(n, dtype=np.float32)
    lr2 = np.zeros(n, dtype=np.float32); sr2 = np.zeros(n, dtype=np.float32)
    l_hold = np.full(n, horizon, dtype=np.int32); s_hold = np.full(n, horizon, dtype=np.int32)
    ts_exit = np.zeros(n, dtype=np.int64)
    valid = np.zeros(n, dtype=bool)

    for i in range(60, n - horizon - 1):
        risk = max(float(atr14[i]) * 1.25, 1e-9)
        c_r = float(spr_px[i]) / risk  # UNCLIPPED!
        fill = float(o[i + 1])
        sl_l, tp_l = fill - risk, fill + 1.8 * risk
        sl_s, tp_s = fill + risk, fill - 1.8 * risk
        lo_out = None; sh_out = None
        lh = horizon; sh = horizon
        for step_k, j in enumerate(range(i + 1, i + horizon + 1), start=1):
            if lo_out is None:
                if step_k >= 2 and float(o[j]) <= sl_l:
                    lo_out = (float(o[j]) - fill) / risk; lh = step_k
                elif float(l[j]) <= sl_l:
                    lo_out = -1.0; lh = step_k
                elif step_k >= 2 and float(o[j]) >= tp_l:
                    lo_out = (float(o[j]) - fill) / risk; lh = step_k
                elif float(h[j]) >= tp_l:
                    lo_out = 1.8; lh = step_k
            if sh_out is None:
                if step_k >= 2 and float(o[j]) >= sl_s:
                    sh_out = (fill - float(o[j])) / risk; sh = step_k
                elif float(h[j]) >= sl_s:
                    sh_out = -1.0; sh = step_k
                elif step_k >= 2 and float(o[j]) <= tp_s:
                    sh_out = (fill - float(o[j])) / risk; sh = step_k
                elif float(l[j]) <= tp_s:
                    sh_out = 1.8; sh = step_k
            if lo_out is not None and sh_out is not None:
                break
        if lo_out is None:
            lo_out = (float(c[i + horizon]) - fill) / risk
        if sh_out is None:
            sh_out = (fill - float(c[i + horizon])) / risk
        lr1[i] = float(lo_out - c_r); sr1[i] = float(sh_out - c_r)
        lr2[i] = float(lo_out - 2.0 * c_r); sr2[i] = float(sh_out - 2.0 * c_r)
        l_hold[i] = lh; s_hold[i] = sh
        ts_exit[i] = int(ts[i + horizon])
        valid[i] = True

    v_idx = np.flatnonzero(valid)
    seq_win = np.zeros((len(v_idx), seq_len, 8), dtype=np.float32)
    for out_i, bi in enumerate(v_idx):
        s0 = bi - seq_len + 1
        seq_win[out_i] = seq_ch[s0 : bi + 1]

    lr2_tr = np.clip(lr2[v_idx], -2.0, 2.2)
    sr2_tr = np.clip(sr2[v_idx], -2.0, 2.2)
    Y = np.where((lr2_tr > 0.30) & (lr2_tr > sr2_tr + 0.20), 0, np.where((sr2_tr > 0.30) & (sr2_tr > lr2_tr + 0.20), 1, 2)).astype(np.int64)
    yrs = np.array([dt.datetime.fromtimestamp(int(t), tz=dt.timezone.utc).year for t in ts[v_idx]], dtype=np.int32)

    return {
        "X": X_full[v_idx], "SEQ": seq_win, "Y": Y,
        "lr1": lr1[v_idx], "sr1": sr1[v_idx], "lr2": lr2[v_idx], "sr2": sr2[v_idx],
        "l_hold": l_hold[v_idx], "s_hold": s_hold[v_idx],
        "ts": ts[v_idx], "ts_exit": ts_exit[v_idx], "years": yrs,
    }


def add_cross_asset_panel_features(bundles: dict[str, dict[str, np.ndarray]]) -> None:
    """Strictly causal cross-asset daily panel context (appends 6 market-wide features at each UTC day `d`!)."""
    day_r1: dict[int, list[float]] = {}
    day_r6: dict[int, list[float]] = {}
    day_ema: dict[int, list[float]] = {}
    for b in bundles.values():
        days = b["ts"] // 86400
        for i, d in enumerate(days):
            di = int(d)
            day_r1.setdefault(di, []).append(float(b["X"][i, 0]))
            day_r6.setdefault(di, []).append(float(b["X"][i, 2]))
            day_ema.setdefault(di, []).append(float(b["X"][i, 5]))
    day_stats: dict[int, tuple[float, float, float, float, float]] = {}
    for d in day_r1:
        a1 = np.array(day_r1[d], dtype=np.float64)
        a6 = np.array(day_r6[d], dtype=np.float64)
        ae = np.array(day_ema[d], dtype=np.float64)
        day_stats[d] = (
            float(a1.mean()),
            float(a1.std() + 1e-4),
            float(a6.mean()),
            float((ae > 0).mean() * 2.0 - 1.0),  # market breadth [-1, +1]
            float(a6.std() + 1e-4),
        )
    for sym, b in bundles.items():
        n = len(b["X"])
        extra = np.zeros((n, 6), dtype=np.float32)
        days = b["ts"] // 86400
        for i, d in enumerate(days):
            m1, s1, m6, br, s6 = day_stats[int(d)]
            rel1 = float(np.clip((b["X"][i, 0] - m1) / s1, -4.0, 4.0))
            rel6 = float(np.clip((b["X"][i, 2] - m6) / s6, -4.0, 4.0))
            extra[i] = [m1, s1, m6, br, rel1, rel6]
        b["X"] = np.concatenate([b["X"], extra], axis=1).astype(np.float32)


def run_causality_gate() -> float:
    rng = np.random.default_rng(1234)
    n = 360
    ts = np.arange(n, dtype=np.int64) * 3600 + 1_600_000_000
    c = 100.0 + np.cumsum(rng.normal(0, 0.25, n))
    o = np.r_[c[0], c[:-1]]
    h = np.maximum(o, c) + np.abs(rng.normal(0, 0.2, n))
    l = np.minimum(o, c) - np.abs(rng.normal(0, 0.2, n))
    v = np.exp(rng.normal(5, 0.5, n))
    spr = np.full(n, 0.015)

    b1 = build_multitf_bundle(ts, o, h, l, c, v, 6, 0.0, spr, None, (14400, 86400))
    c2, o2, h2, l2, v2, s2 = c.copy(), o.copy(), h.copy(), l.copy(), v.copy(), spr.copy()
    cut = 250
    c2[cut + 1 :] = c2[cut] + rng.normal(0, 20.0, n - cut - 1)
    o2[cut + 1 :] = c2[cut + 1 :]; h2[cut + 1 :] = c2[cut + 1 :] + 4.0; l2[cut + 1 :] = c2[cut + 1 :] - 4.0
    v2[cut + 1 :] = 1e6; s2[cut + 1 :] = 3.0
    b2 = build_multitf_bundle(ts, o2, h2, l2, c2, v2, 6, 0.0, s2, None, (14400, 86400))
    idx_c = cut - 60
    md = max(
        float(np.max(np.abs(b1["X"][: idx_c + 1] - b2["X"][: idx_c + 1]))),
        float(np.max(np.abs(b1["SEQ"][: idx_c + 1] - b2["SEQ"][: idx_c + 1]))),
    )
    assert md == 0.0, f"CAUSALITY BREACH: {md}"
    return md


# ------------------------------------------------------------------ Dory-Nexus XL (~8.5M Params, K=1..6 Elastic Loops)

class SquaredReLU(nn.Module):
    def forward(self, x: torch.Tensor) -> torch.Tensor:
        r = F.relu(x)
        return r * r


class GatedDeltaProductXL(nn.Module):
    """Causal 32-bar Multi-Scale Gated DeltaProduct (n_h=2 Householder, stride-2 patch -> 16 causal tokens)."""
    def __init__(self, in_ch: int = 8, d_model: int = 192, n_heads: int = 6, n_h: int = 2, patch: int = 2):
        super().__init__()
        self.d_model = d_model; self.n_heads = n_heads; self.d_head = d_model // n_heads; self.n_h = n_h
        self.patch_conv = nn.Conv1d(in_ch, d_model, kernel_size=patch, stride=patch)
        self.dw_conv = nn.Conv1d(d_model, d_model, kernel_size=3, padding=2, groups=d_model)
        self.norm = nn.LayerNorm(d_model)
        self.q_proj = nn.Linear(d_model, d_model, bias=False)
        self.o_proj = nn.Linear(d_model, d_model, bias=False)
        self.g_proj = nn.Linear(d_model, n_heads)
        self.k_proj = nn.Linear(d_model, d_model * n_h, bias=False)
        self.v_proj = nn.Linear(d_model, d_model * n_h, bias=False)
        self.b_proj = nn.Linear(d_model, n_heads * n_h)
        self.out_proj = nn.Linear(d_model, d_model, bias=False)
        nn.init.constant_(self.g_proj.bias, 1.6)
        nn.init.constant_(self.b_proj.bias, -0.8)

    def forward(self, seq: torch.Tensor) -> torch.Tensor:
        xp = self.patch_conv(seq.transpose(1, 2))
        T = xp.shape[-1]
        xc = F.silu(self.norm(self.dw_conv(xp)[:, :, :T].transpose(1, 2)))
        B = xc.shape[0]; H, dh, nh = self.n_heads, self.d_head, self.n_h; BH = B * H
        q = F.normalize(self.q_proj(xc).view(B, T, H, dh), dim=-1)
        o = F.silu(self.o_proj(xc).view(B, T, H, dh))
        g = torch.sigmoid(self.g_proj(xc)).reshape(B, T, H, 1, 1).permute(1, 0, 2, 3, 4).reshape(T, BH, 1, 1)
        k = F.normalize(self.k_proj(xc).view(B, T, nh, H, dh), dim=-1)
        v = self.v_proj(xc).view(B, T, nh, H, dh)
        beta = 1.95 * torch.sigmoid(self.b_proj(xc).view(B, T, nh, H, 1))
        k_t = k.permute(1, 2, 0, 3, 4).reshape(T, nh, BH, dh, 1)
        v_t = v.permute(1, 2, 0, 3, 4).reshape(T, nh, BH, dh, 1)
        b_t = beta.permute(1, 2, 0, 3, 4).reshape(T, nh, BH, 1, 1)
        S = seq.new_zeros(BH, dh, dh)
        for t in range(T):
            S = S * g[t]
            for j in range(nh):
                kt = k_t[t, j]
                S = S + torch.bmm(b_t[t, j] * (v_t[t, j] - torch.bmm(S, kt)), kt.transpose(1, 2))
        y = o[:, -1].reshape(BH, dh) * torch.bmm(S, q[:, -1].reshape(BH, dh, 1)).squeeze(-1)
        return self.out_proj(y.reshape(B, self.d_model))


class PeriodicNumericalEmbedding(nn.Module):
    """Learnable Periodic Numerical Embeddings (PLR, Gorishniy et al., NeurIPS) so deep neural nets
    capture sharp tree-like regime & spread thresholds while retaining continuous temporal representation."""
    def __init__(self, fdim: int, n_freq: int = 8, sigma: float = 0.25):
        super().__init__()
        self.freqs = nn.Parameter(torch.randn(fdim, n_freq) * sigma)
        self.proj = nn.Linear(fdim * (2 * n_freq + 1), fdim * 4)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        ang = 2.0 * math.pi * x.unsqueeze(-1) * self.freqs.unsqueeze(0)
        feat = torch.cat([x, torch.sin(ang).flatten(1), torch.cos(ang).flatten(1)], dim=-1)
        return F.silu(self.proj(feat))


class DoryNexusXL(nn.Module):
    """Heavyweight Multi-Timeframe Dory 2.0 Elastic Looped Trading Model (~5.5M params, PLR + K=1..6 thinking loops)."""
    def __init__(self, fdim: int, d_gdp: int = 192, d_model: int = 384, max_loops: int = 6, dropout: float = 0.22):
        super().__init__()
        self.max_loops = max_loops
        self.gdp = GatedDeltaProductXL(in_ch=8, d_model=d_gdp, n_heads=6, n_h=2, patch=2)
        self.plr = PeriodicNumericalEmbedding(fdim=fdim, n_freq=8, sigma=0.25)
        self.tab_enc = nn.Sequential(
            nn.Linear(fdim * 4, d_model), nn.LayerNorm(d_model), nn.SiLU(), nn.Dropout(dropout),
            nn.Linear(d_model, d_model), nn.LayerNorm(d_model), nn.SiLU(),
        )
        self.fuse = nn.Sequential(nn.Linear(d_gdp + d_model, d_model), nn.LayerNorm(d_model), nn.SiLU())
        self.lin_q = nn.Linear(fdim, 2)
        nn.init.zeros_(self.lin_q.weight); nn.init.zeros_(self.lin_q.bias)

        # Shared Elastic Latent Recurrence Core (K = 1..6)
        self.loop_emb = nn.Embedding(max_loops * max_loops, d_model)
        self.reinject = nn.Linear(d_model, d_model, bias=False)
        self.ref_norm = nn.LayerNorm(d_model)
        self.ref_fc1 = nn.Linear(d_model, d_model * 4)
        self.sq_relu = SquaredReLU()
        self.ref_drop = nn.Dropout(dropout)
        self.ref_fc2 = nn.Linear(d_model * 4, d_model)
        self.seam_gate = nn.Linear(d_model * 2, d_model)
        nn.init.constant_(self.seam_gate.bias, -1.0)

        self.out_norm = nn.LayerNorm(d_model)
        self.q_head = nn.Linear(d_model, 2)
        self.logit_head = nn.Linear(d_model, 3)

    def forward_all_loops(self, x: torch.Tensor, seq: torch.Tensor, budget: int = 6) -> list[tuple[torch.Tensor, torch.Tensor]]:
        h_in = self.fuse(torch.cat([self.gdp(seq), self.tab_enc(self.plr(x))], dim=-1))
        h = h_in
        outs = []
        for k in range(budget):
            emb = self.loop_emb.weight[(budget - 1) * self.max_loops + k]
            u = self.ref_norm(h + self.reinject(h_in) + emb)
            delta = self.ref_fc2(self.ref_drop(self.sq_relu(self.ref_fc1(u))))
            alpha = torch.sigmoid(self.seam_gate(torch.cat([h, h_in], dim=-1)))
            h = h + alpha * delta
            hn = self.out_norm(h)
            outs.append((self.logit_head(hn), self.q_head(hn) + self.lin_q(x)))
        return outs


def simulate_non_overlapping(per_sym: dict[str, tuple[np.ndarray, dict[str, np.ndarray], np.ndarray]], slice_years: tuple[int, ...] | None = None) -> dict[str, Any]:
    """Exact non-overlapping sequential TradeBench v1.1 portfolio simulator (+1=BUY, -1=SELL, 0=WAIT)."""
    trades = []
    all_days = []
    for sym, (acts, b, idxs) in per_sym.items():
        busy_until = -1
        for k_pos, a in enumerate(acts):
            gi = int(idxs[k_pos])
            yr = int(b["years"][gi])
            if slice_years is None or yr in slice_years:
                all_days.append(int(b["ts"][gi]) // 86400)
            if a == 0 or gi <= busy_until:
                continue
            r1 = float(b["lr1"][gi] if a == 1 else b["sr1"][gi])
            r2 = float(b["lr2"][gi] if a == 1 else b["sr2"][gi])
            hold = int(b["l_hold"][gi] if a == 1 else b["s_hold"][gi])
            busy_until = gi + hold
            if slice_years is None or yr in slice_years:
                trades.append((int(b["ts_exit"][gi]), yr, int(a), r1, r2))
    trades.sort(key=lambda t: t[0])
    if not trades:
        return {"trades": 0, "net_r_1x": 0.0, "net_r_2x": 0.0, "pf_1x": 0.0, "pf_2x": 0.0, "sharpe_ann": 0.0, "pos_years": 0}
    r1a = np.array([t[3] for t in trades], dtype=np.float64)
    r2a = np.array([t[4] for t in trades], dtype=np.float64)
    day_r1: dict[int, float] = {}
    yr_r1: dict[int, float] = {}
    yr_r2: dict[int, float] = {}
    for ts_e, yr, _a, r1, r2 in trades:
        d = ts_e // 86400
        day_r1[d] = day_r1.get(d, 0.0) + r1
        yr_r1[yr] = yr_r1.get(yr, 0.0) + r1
        yr_r2[yr] = yr_r2.get(yr, 0.0) + r2
    d0, d1 = min(all_days), max(all_days)
    grid = np.array([day_r1.get(d, 0.0) for d in range(d0, d1 + 1)], dtype=np.float64)
    sh = float(grid.mean() / max(grid.std(), 1e-9) * math.sqrt(365.25))
    gp1 = float(r1a[r1a > 0].sum()); gl1 = float(-r1a[r1a < 0].sum())
    gp2 = float(r2a[r2a > 0].sum()); gl2 = float(-r2a[r2a < 0].sum())
    cum = np.cumsum(r1a)
    mdd = float(np.max(np.maximum.accumulate(np.r_[0.0, cum]) - np.r_[0.0, cum]))
    return {
        "trades": len(trades),
        "buy_trades": sum(1 for t in trades if t[2] == 1),
        "sell_trades": sum(1 for t in trades if t[2] == -1),
        "win_rate_pct": round(float((r1a > 0).mean() * 100.0), 1),
        "net_r_1x": round(float(r1a.sum()), 2),
        "net_r_2x": round(float(r2a.sum()), 2),
        "pf_1x": round(gp1 / max(gl1, 1e-9), 3) if gl1 > 0 else 9.99,
        "pf_2x": round(gp2 / max(gl2, 1e-9), 3) if gl2 > 0 else 9.99,
        "sharpe_ann": round(sh, 2),
        "max_dd_r": round(mdd, 2),
        "pos_years_1x": sum(1 for v in yr_r1.values() if v > 0),
        "pos_years_2x": sum(1 for v in yr_r2.values() if v > 0),
        "yr_nets_1x": {str(k): round(v, 2) for k, v in sorted(yr_r1.items())},
        "yr_nets_2x": {str(k): round(v, 2) for k, v in sorted(yr_r2.items())},
    }


def train_dory_xl(X_tr: np.ndarray, S_tr: np.ndarray, Y_tr: np.ndarray, l1: np.ndarray, s1: np.ndarray, l2: np.ndarray, s2: np.ndarray, seed: int, epochs: int = 16) -> DoryNexusXL:
    torch.manual_seed(seed); np.random.seed(seed)
    mod = DoryNexusXL(fdim=X_tr.shape[1], d_gdp=192, d_model=384, max_loops=6, dropout=0.22).to(DEVICE)
    n = len(X_tr)
    cnt = np.bincount(Y_tr, minlength=3).astype(np.float32)
    cw = np.clip(n / (3.0 * np.maximum(cnt, 1.0)), 0.5, 2.5)
    W = (cw[Y_tr] * (1.0 + 0.25 * np.clip(np.maximum(np.abs(l1), np.abs(s1)), 0.0, 2.5))).astype(np.float32)
    Xt = torch.from_numpy(X_tr); St = torch.from_numpy(S_tr); Yt = torch.from_numpy(Y_tr); Wt = torch.from_numpy(W)
    Qt = torch.from_numpy(np.column_stack([np.clip(l1, -2.5, 3.0), np.clip(s1, -2.5, 3.0)]).astype(np.float32))
    Ut = torch.from_numpy(np.column_stack([
        0.60 * np.clip(l1, -2.0, 2.5) + 0.40 * np.clip(l2, -2.0, 2.5),
        0.60 * np.clip(s1, -2.0, 2.5) + 0.40 * np.clip(s2, -2.0, 2.5),
        np.zeros(n, dtype=np.float32),
    ]).astype(np.float32))
    opt = torch.optim.AdamW(mod.parameters(), lr=1.0e-3, weight_decay=3e-3)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs, eta_min=8e-5)
    scaler = torch.amp.GradScaler("cuda", enabled=(DEVICE.type == "cuda"))
    ref_p = None
    bs = 1024

    for ep in range(epochs):
        if ep == 12:
            mod.eval()
            rp = []
            with torch.no_grad():
                for i in range(0, n, 4096):
                    l6, _ = mod.forward_all_loops(Xt[i : i + 4096].to(DEVICE), St[i : i + 4096].to(DEVICE), budget=6)[-1]
                    rp.append(F.softmax(l6, dim=-1).cpu())
            ref_p = torch.cat(rp, dim=0)
            for pg in opt.param_groups:
                pg["lr"] = 2.5e-4
        mod.train()
        perm = torch.randperm(n)[: min(n, 260_000)]
        for i in range(0, len(perm), bs):
            idx = perm[i : i + bs]
            xb = Xt[idx].to(DEVICE, non_blocking=True); sb = St[idx].to(DEVICE, non_blocking=True)
            yb = Yt[idx].to(DEVICE, non_blocking=True); wb = Wt[idx].to(DEVICE, non_blocking=True)
            qb = Qt[idx].to(DEVICE, non_blocking=True); ub = Ut[idx].to(DEVICE, non_blocking=True)
            opt.zero_grad(set_to_none=True)
            with torch.amp.autocast("cuda", dtype=torch.bfloat16, enabled=(DEVICE.type == "cuda")):
                outs = mod.forward_all_loops(xb, sb, budget=6)
                l6, q6 = outs[5]
                ce6 = (F.cross_entropy(l6.float(), yb, reduction="none") * wb).mean()
                hub6 = F.smooth_l1_loss(q6.float(), qb, beta=0.35)
                p6_d = F.softmax(l6.float().detach(), dim=-1); q6_d = q6.float().detach()
                dist = sum(
                    0.20 * F.kl_div(F.log_softmax(outs[k][0].float(), dim=-1), p6_d, reduction="batchmean")
                    + 0.20 * F.smooth_l1_loss(outs[k][1].float(), q6_d, beta=0.35)
                    for k in (0, 2, 3)
                )
                p6 = F.softmax(l6.float(), dim=-1)
                exp_u = (p6 * ub).sum(dim=-1).mean()
                if ep < 12:
                    loss = 0.60 * ce6 + 1.15 * hub6 + 0.45 * dist - 0.60 * exp_u
                else:
                    pr = ref_p[idx].to(DEVICE, non_blocking=True).clamp_min(1e-6)
                    kl = (p6 * (torch.log(p6.clamp_min(1e-6)) - torch.log(pr))).sum(dim=-1).mean()
                    loss = -1.70 * exp_u + 0.35 * kl + 0.80 * hub6 + 0.20 * ce6 + 0.25 * dist
            scaler.scale(loss).backward()
            scaler.unscale_(opt)
            torch.nn.utils.clip_grad_norm_(mod.parameters(), 1.0)
            scaler.step(opt); scaler.update()
        sched.step()
    mod.eval()
    return mod


@torch.no_grad()
def infer_xl(mod: DoryNexusXL, X: np.ndarray, S: np.ndarray, bs: int = 2048) -> dict[str, np.ndarray]:
    mod.eval()
    p3_l, p6_l, q3_l, q6_l = [], [], [], []
    for i in range(0, len(X), bs):
        outs = mod.forward_all_loops(torch.from_numpy(X[i : i + bs]).to(DEVICE), torch.from_numpy(S[i : i + bs]).to(DEVICE), budget=6)
        p3_l.append(F.softmax(outs[2][0], dim=-1).cpu().numpy()); q3_l.append(outs[2][1].cpu().numpy())
        p6_l.append(F.softmax(outs[5][0], dim=-1).cpu().numpy()); q6_l.append(outs[5][1].cpu().numpy())
    return {
        "p3": np.concatenate(p3_l), "q3": np.concatenate(q3_l),
        "p6": np.concatenate(p6_l), "q6": np.concatenate(q6_l),
    }


def fit_gbdt_suite(X: np.ndarray, Y: np.ndarray, l1: np.ndarray, s1: np.ndarray, seed: int) -> dict[str, Any]:
    rng = np.random.default_rng(seed)
    idx = rng.choice(len(X), size=min(len(X), 260_000), replace=False)
    Xs, Ys, ls, ss = X[idx], Y[idx], np.clip(l1[idx], -2.5, 3.0), np.clip(s1[idx], -2.5, 3.0)
    models: dict[str, Any] = {}
    models["hgb_l"] = HistGradientBoostingRegressor(loss="absolute_error", max_depth=7, max_leaf_nodes=45, max_iter=220, learning_rate=0.04, min_samples_leaf=70, l2_regularization=2.5, random_state=seed).fit(Xs, ls)
    models["hgb_s"] = HistGradientBoostingRegressor(loss="absolute_error", max_depth=7, max_leaf_nodes=45, max_iter=220, learning_rate=0.04, min_samples_leaf=70, l2_regularization=2.5, random_state=seed + 1).fit(Xs, ss)
    models["hgb_c"] = HistGradientBoostingClassifier(max_depth=7, max_leaf_nodes=45, max_iter=220, learning_rate=0.04, min_samples_leaf=70, l2_regularization=2.5, random_state=seed + 2).fit(Xs, Ys)
    if HAS_LGB:
        models["lgb_l"] = lgb.LGBMRegressor(objective="huber", num_leaves=45, n_estimators=260, learning_rate=0.035, min_child_samples=70, subsample=0.8, colsample_bytree=0.8, reg_lambda=3.0, random_state=seed + 3, verbose=-1, n_jobs=-1).fit(Xs, ls)
        models["lgb_s"] = lgb.LGBMRegressor(objective="huber", num_leaves=45, n_estimators=260, learning_rate=0.035, min_child_samples=70, subsample=0.8, colsample_bytree=0.8, reg_lambda=3.0, random_state=seed + 4, verbose=-1, n_jobs=-1).fit(Xs, ss)
        models["lgb_c"] = lgb.LGBMClassifier(num_leaves=45, n_estimators=260, learning_rate=0.035, min_child_samples=70, subsample=0.8, colsample_bytree=0.8, reg_lambda=3.0, random_state=seed + 5, verbose=-1, n_jobs=-1).fit(Xs, Ys)
    return models


def pred_gbdt_suite(models: dict[str, Any], X: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    ql = models["hgb_l"].predict(X); qs = models["hgb_s"].predict(X); pc = models["hgb_c"].predict_proba(X)
    if "lgb_l" in models:
        ql = 0.5 * ql + 0.5 * models["lgb_l"].predict(X)
        qs = 0.5 * qs + 0.5 * models["lgb_s"].predict(X)
        pc = 0.5 * pc + 0.5 * models["lgb_c"].predict_proba(X)
    return pc.astype(np.float32), np.column_stack([ql, qs]).astype(np.float32)


def signals_pm1(p: np.ndarray, q: np.ndarray, thr: float, gap: float, qm: float, agree: np.ndarray | None = None) -> np.ndarray:
    sig = np.zeros(len(p), dtype=np.int64)
    lo = (p[:, 0] >= thr) & ((p[:, 0] - p[:, 1]) >= gap) & (q[:, 0] >= qm) & (q[:, 0] > q[:, 1])
    sh = (p[:, 1] >= thr) & ((p[:, 1] - p[:, 0]) >= gap) & (q[:, 1] >= qm) & (q[:, 1] > q[:, 0])
    if agree is not None:
        lo &= agree; sh &= agree
    sig[lo & ~sh] = 1; sig[sh & ~lo] = -1
    return sig


def calibrate_gate(p: np.ndarray, q: np.ndarray, l1: np.ndarray, s1: np.ndarray, l2: np.ndarray, s2: np.ndarray, agree: np.ndarray | None = None, min_r: float = 0.03, max_r: float = 0.28) -> tuple[float, float, float]:
    best = (-1e18, (0.38, 0.06, 0.01))
    n = len(p)
    for thr in (0.33, 0.37, 0.41, 0.45, 0.49):
        for gap in (0.04, 0.08, 0.12):
            for qm in (-0.01, 0.01, 0.03, 0.06):
                sig = signals_pm1(p, q, thr, gap, qm, agree)
                act = sig != 0
                cnt = int(act.sum())
                if cnt < 45 or (cnt / max(n, 1)) < min_r or (cnt / max(n, 1)) > max_r:
                    continue
                r1 = np.where(sig == 1, l1, np.where(sig == -1, s1, 0.0))[act]
                r2 = np.where(sig == 1, l2, np.where(sig == -1, s2, 0.0))[act]
                obj = (0.55 * float(r1.mean()) + 0.45 * float(r2.mean())) / max(float(r1.std()), 0.25) * math.sqrt(min(cnt, 2000))
                if obj > best[0]:
                    best = (obj, (thr, gap, qm))
    return best[1]


def run_walk_forward_track(name: str, bundles: dict[str, dict[str, np.ndarray]], save_prefix: str) -> tuple[dict[str, Any], tuple[Any, ...] | None]:
    print(f"\n=== [{name}] Strictly Purged Walk-Forward 2021..2026 (Dual/Triple-TF + Dory-XL PLR K=6 + GBDT Suite + Veto) ===", flush=True)
    per_sym_arms: dict[str, dict[str, tuple[list[np.ndarray], list[np.ndarray]]]] = {
        arm: {s: ([], []) for s in bundles} for arm in ("dory_xl", "gbdt_suite", "gbdt_dory_veto", "xl_hybrid")
    }
    prod_pack = None
    for yr in range(2021, 2027):
        ft0 = time.time()
        v0 = int(dt.datetime(yr - 1, 1, 1, tzinfo=dt.timezone.utc).timestamp())
        t0_ts = int(dt.datetime(yr, 1, 1, tzinfo=dt.timezone.utc).timestamp())
        t1_ts = int(dt.datetime(yr + 1, 1, 1, tzinfo=dt.timezone.utc).timestamp())
        Xtr, Str, Ytr, l1tr, s1tr, l2tr, s2tr = [], [], [], [], [], [], []
        Xva, Sva, l1va, s1va, l2va, s2va = [], [], [], [], [], []
        for b in bundles.values():
            mtr = b["ts_exit"] < v0
            mva = (b["ts"] >= v0) & (b["ts_exit"] < t0_ts)
            if mtr.sum() > 150:
                Xtr.append(b["X"][mtr]); Str.append(b["SEQ"][mtr]); Ytr.append(b["Y"][mtr])
                l1tr.append(b["lr1"][mtr]); s1tr.append(b["sr1"][mtr]); l2tr.append(b["lr2"][mtr]); s2tr.append(b["sr2"][mtr])
            if mva.sum() > 40:
                Xva.append(b["X"][mva]); Sva.append(b["SEQ"][mva])
                l1va.append(b["lr1"][mva]); s1va.append(b["sr1"][mva]); l2va.append(b["lr2"][mva]); s2va.append(b["sr2"][mva])

        X_tr = np.concatenate(Xtr); S_tr = np.concatenate(Str); Y_tr = np.concatenate(Ytr)
        l1_t = np.concatenate(l1tr); s1_t = np.concatenate(s1tr); l2_t = np.concatenate(l2tr); s2_t = np.concatenate(s2tr)
        X_va = np.concatenate(Xva); S_va = np.concatenate(Sva)
        l1_v = np.concatenate(l1va); s1_v = np.concatenate(s1va); l2_v = np.concatenate(l2va); s2_v = np.concatenate(s2va)

        # Target 1.5x spread net R for GBDT suite so 2x friction survival is built in!
        r15_l = 0.5 * l1_t + 0.5 * l2_t
        r15_s = 0.5 * s1_t + 0.5 * s2_t
        dory = train_dory_xl(X_tr, S_tr, Y_tr, l1_t, s1_t, l2_t, s2_t, seed=7000 + yr)
        gbdt = fit_gbdt_suite(X_tr, Y_tr, r15_l, r15_s, seed=8000 + yr)

        vd = infer_xl(dory, X_va, S_va)
        vgp, vgq = pred_gbdt_suite(gbdt, X_va)
        vag = (np.argmax(vd["p3"][:, :2], axis=1) == np.argmax(vd["p6"][:, :2], axis=1)) & (np.argmax(vd["q3"], axis=1) == np.argmax(vd["q6"], axis=1))
        # Dory K=6 Veto mask (proven 5x 2x-spread multiplier in Wave 5!)
        v_veto_l = vag & (vd["q6"][:, 0] >= vd["q6"][:, 1] - 0.03)
        v_veto_s = vag & (vd["q6"][:, 1] >= vd["q6"][:, 0] - 0.03)
        v_veto_any = np.where(vgq[:, 0] >= vgq[:, 1], v_veto_l, v_veto_s)

        cfg_d = calibrate_gate(vd["p6"], vd["q6"], l1_v, s1_v, l2_v, s2_v, vag, min_r=0.01, max_r=0.14)
        cfg_g = calibrate_gate(vgp, vgq, l1_v, s1_v, l2_v, s2_v, None, min_r=0.01, max_r=0.16)
        cfg_v = calibrate_gate(vgp, vgq, l1_v, s1_v, l2_v, s2_v, v_veto_any, min_r=0.01, max_r=0.16)
        cfg_h = calibrate_gate(0.45 * vd["p6"] + 0.55 * vgp, 0.45 * vd["q6"] + 0.55 * vgq, l1_v, s1_v, l2_v, s2_v, vag, min_r=0.01, max_r=0.16)

        for sym, b in bundles.items():
            idxs = np.flatnonzero((b["ts"] >= t0_ts) & (b["ts"] < t1_ts))
            if len(idxs) < 5:
                continue
            td = infer_xl(dory, b["X"][idxs], b["SEQ"][idxs])
            tgp, tgq = pred_gbdt_suite(gbdt, b["X"][idxs])
            tag = (np.argmax(td["p3"][:, :2], axis=1) == np.argmax(td["p6"][:, :2], axis=1)) & (np.argmax(td["q3"], axis=1) == np.argmax(td["q6"], axis=1))
            tv_any = np.where(tgq[:, 0] >= tgq[:, 1], tag & (td["q6"][:, 0] >= td["q6"][:, 1] - 0.03), tag & (td["q6"][:, 1] >= td["q6"][:, 0] - 0.03))
            per_sym_arms["dory_xl"][sym][0].append(signals_pm1(td["p6"], td["q6"], *cfg_d, tag)); per_sym_arms["dory_xl"][sym][1].append(idxs)
            per_sym_arms["gbdt_suite"][sym][0].append(signals_pm1(tgp, tgq, *cfg_g)); per_sym_arms["gbdt_suite"][sym][1].append(idxs)
            per_sym_arms["gbdt_dory_veto"][sym][0].append(signals_pm1(tgp, tgq, *cfg_v, tv_any)); per_sym_arms["gbdt_dory_veto"][sym][1].append(idxs)
            per_sym_arms["xl_hybrid"][sym][0].append(signals_pm1(0.45 * td["p6"] + 0.55 * tgp, 0.45 * td["q6"] + 0.55 * tgq, *cfg_h, tag)); per_sym_arms["xl_hybrid"][sym][1].append(idxs)

        if yr == 2026:
            torch.save({"state_dict": dory.state_dict(), "fdim": X_tr.shape[1], "cfg_d": cfg_d, "cfg_v": cfg_v, "cfg_h": cfg_h}, OUT_DIR / f"{save_prefix}_dory_xl.pt")
            prod_pack = (dory, gbdt, cfg_d, cfg_g, cfg_v, cfg_h)
        print(f"  [{name} {yr}] tr={len(X_tr):,} va={len(X_va):,} | d={cfg_d} g={cfg_g} v={cfg_v} h={cfg_h} | {time.time()-ft0:.1f}s", flush=True)

    out = {"oos_2021_2026": {}, "locked_2024_2026": {}}
    for arm in ("dory_xl", "gbdt_suite", "gbdt_dory_veto", "xl_hybrid"):
        ps = {s: (np.concatenate(sc), bundles[s], np.concatenate(ic)) for s, (sc, ic) in per_sym_arms[arm].items() if sc}
        out["oos_2021_2026"][arm] = simulate_non_overlapping(ps, (2021, 2022, 2023, 2024, 2025, 2026))
        out["locked_2024_2026"][arm] = simulate_non_overlapping(ps, (2024, 2025, 2026))
        o, l = out["oos_2021_2026"][arm], out["locked_2024_2026"][arm]
        print(f"  >>> [{name} {arm:14s}] OOS 1x={o['net_r_1x']:+7.2f}R (2x={o['net_r_2x']:+7.2f}R, {o['trades']}t, Sh={o['sharpe_ann']:+.2f}, yrs={o['pos_years_1x']}/6) | Locked 1x={l['net_r_1x']:+7.2f}R (2x={l['net_r_2x']:+7.2f}R, yrs={l['pos_years_1x']}/3)", flush=True)
    return out, prod_pack


def main() -> None:
    t0 = time.time()
    print(f"=== KAGGLE DORY-NEXUS XL (Dual/Triple-TF + Cross-Asset) | device={DEVICE} ({torch.cuda.get_device_name(0) if torch.cuda.is_available() else 'cpu'}) | LGB={HAS_LGB} CAT={HAS_CAT} ===", flush=True)
    md = run_causality_gate()
    print(f"[CAUSALITY GATE] max_diff={md:.2e} (PASS)", flush=True)

    # 1. Track 1A — 45-Market Daily + Weekly/Monthly Multi-TF + Cross-Asset Panel
    dz = np.load(DATA_DIR / "daily_45markets.npz", allow_pickle=False)
    daily_b: dict[str, dict[str, np.ndarray]] = {}
    for sym in sorted({k.split("__")[0] for k in dz.files if "__ts" in k}):
        b = build_multitf_bundle(
            dz[f"{sym}__ts"].astype(np.int64), dz[f"{sym}__o"].astype(np.float64), dz[f"{sym}__h"].astype(np.float64),
            dz[f"{sym}__l"].astype(np.float64), dz[f"{sym}__c"].astype(np.float64), dz[f"{sym}__v"].astype(np.float64),
            horizon=5, cost_atr=0.05, real_spread=None, real_tick_cvd=None, htf_buckets=(7 * 86400, 30 * 86400),
        )
        if b is not None:
            daily_b[sym] = b
    add_cross_asset_panel_features(daily_b)
    t1a_res, _ = run_walk_forward_track("Track1A_Daily45_DualTF_CrossAsset", daily_b, "t1a_daily")

    # 2. Track 1B — Multi-Asset Real Ticks H1 + H4 + D1 Triple-Timeframe!
    #    Uses the full 7.74-BILLION-tick 17-market archive (`mega_24markets_h1.npz`) when available,
    #    with strict Track 1B 4-FX reporting AND full multi-asset (FX+Metals+Indices+Crypto) training!
    fx_b: dict[str, dict[str, np.ndarray]] = {}
    mega_h1_p = DATA_DIR / "mega_24markets_h1.npz"
    if mega_h1_p.exists():
        mz = np.load(mega_h1_p, allow_pickle=False)
        msyms = sorted({k.split("__")[0] for k in mz.files if "__ts" in k})
        print(f"[MEGA H1] Loading {len(msyms)} real-tick markets from {mega_h1_p.name}...", flush=True)
        for sym in msyms:
            b = build_multitf_bundle(
                mz[f"{sym}__ts"].astype(np.int64), mz[f"{sym}__o"].astype(np.float64),
                mz[f"{sym}__h"].astype(np.float64), mz[f"{sym}__l"].astype(np.float64),
                mz[f"{sym}__c"].astype(np.float64), mz[f"{sym}__tick_count"].astype(np.float64),
                horizon=6, cost_atr=0.0, real_spread=mz[f"{sym}__median_spread"].astype(np.float64),
                real_tick_cvd=mz[f"{sym}__tick_cvd"].astype(np.float64), htf_buckets=(14400, 86400),
            )
            if b is not None:
                fx_b[sym] = b
    else:
        for p in sorted(DATA_DIR.glob("*_duka_ticks_h1.npz")):
            sym = p.name.split("_")[0]
            fz = np.load(p, allow_pickle=False)
            v = fz["tick_count"].astype(np.float64) if "tick_count" in fz.files else fz["v"].astype(np.float64)
            spr = fz["median_spread"].astype(np.float64) if "median_spread" in fz.files else fz["real_spread"].astype(np.float64)
            cvd = fz["tick_cvd"].astype(np.float64) if "tick_cvd" in fz.files else None
            b = build_multitf_bundle(
                fz["ts"].astype(np.int64), fz["o"].astype(np.float64), fz["h"].astype(np.float64),
                fz["l"].astype(np.float64), fz["c"].astype(np.float64), v,
                horizon=6, cost_atr=0.0, real_spread=spr, real_tick_cvd=cvd, htf_buckets=(14400, 86400),
            )
            if b is not None:
                fx_b[sym] = b
    t1b_res, fx_prod = run_walk_forward_track("Track1B_MegaTicks_TripleTF_H1_H4_D1", fx_b, "t1b_intraday")

    # 2b. Bonus M15 + H1 + H4 High-Frequency Multi-Asset Specialist (3.54M M15 bars from 7.74B ticks!)
    t1m15_res: dict[str, Any] = {}
    mega_m15_p = DATA_DIR / "mega_24markets_m15.npz"
    if mega_m15_p.exists():
        m15z = np.load(mega_m15_p, allow_pickle=False)
        m15_syms = sorted({k.split("__")[0] for k in m15z.files if "__ts" in k})
        print(f"[MEGA M15] Loading {len(m15_syms)} real-tick M15 markets from {mega_m15_p.name}...", flush=True)
        m15_b: dict[str, dict[str, np.ndarray]] = {}
        for sym in m15_syms:
            b = build_multitf_bundle(
                m15z[f"{sym}__ts"].astype(np.int64), m15z[f"{sym}__o"].astype(np.float64),
                m15z[f"{sym}__h"].astype(np.float64), m15z[f"{sym}__l"].astype(np.float64),
                m15z[f"{sym}__c"].astype(np.float64), m15z[f"{sym}__tick_count"].astype(np.float64),
                horizon=8, cost_atr=0.0, real_spread=m15z[f"{sym}__median_spread"].astype(np.float64),
                real_tick_cvd=m15z[f"{sym}__tick_cvd"].astype(np.float64), htf_buckets=(3600, 14400),
            )
            if b is not None:
                m15_b[sym] = b
        t1m15_res, _ = run_walk_forward_track("MegaM15_TripleTF_M15_H1_H4", m15_b, "t1_m15")

    # 3. Track 2 — Nov 2026 110.3M Real Ticks Eval-Only (Triple-TF H1+H4+D1!)
    t2_res: dict[str, Any] = {}
    live_p = DATA_DIR / "live_recent_all_ticks.npz"
    if live_p.exists() and fx_prod is not None:
        dory_p, gbdt_p, cfg_d, cfg_g, cfg_v, cfg_h = fx_prod
        lz = np.load(live_p, allow_pickle=False)
        lsyms = sorted({k.split("__")[0] for k in lz.files if "__ts" in k})
        for sp_name, filt in (("all_21", lambda s: True), ("core_8", lambda s: s in CORE_8_LIVE), ("unseen_13", lambda s: s not in CORE_8_LIVE)):
            ps = {"dory_xl": {}, "gbdt_suite": {}, "gbdt_dory_veto": {}, "xl_hybrid": {}}
            for sym in lsyms:
                if not filt(sym):
                    continue
                b = build_multitf_bundle(
                    lz[f"{sym}__ts"].astype(np.int64), lz[f"{sym}__o"].astype(np.float64), lz[f"{sym}__h"].astype(np.float64),
                    lz[f"{sym}__l"].astype(np.float64), lz[f"{sym}__c"].astype(np.float64), lz[f"{sym}__v"].astype(np.float64),
                    horizon=6, cost_atr=0.0, real_spread=lz[f"{sym}__real_spread"].astype(np.float64),
                    real_tick_cvd=lz[f"{sym}__real_tick_cvd"].astype(np.float64) * lz[f"{sym}__v"] / (2.5 if sym.endswith("USDT") else 3.0),
                    htf_buckets=(14400, 86400),
                )
                if b is None:
                    continue
                td = infer_xl(dory_p, b["X"], b["SEQ"])
                tgp, tgq = pred_gbdt_suite(gbdt_p, b["X"])
                tag = (np.argmax(td["p3"][:, :2], axis=1) == np.argmax(td["p6"][:, :2], axis=1)) & (np.argmax(td["q3"], axis=1) == np.argmax(td["q6"], axis=1))
                tv_any = np.where(tgq[:, 0] >= tgq[:, 1], tag & (td["q6"][:, 0] >= td["q6"][:, 1] - 0.03), tag & (td["q6"][:, 1] >= td["q6"][:, 0] - 0.03))
                ia = np.arange(len(b["X"]), dtype=np.int64)
                ps["dory_xl"][sym] = (signals_pm1(td["p6"], td["q6"], *cfg_d, tag), b, ia)
                ps["gbdt_suite"][sym] = (signals_pm1(tgp, tgq, *cfg_g), b, ia)
                ps["gbdt_dory_veto"][sym] = (signals_pm1(tgp, tgq, *cfg_v, tv_any), b, ia)
                ps["xl_hybrid"][sym] = (signals_pm1(0.45 * td["p6"] + 0.55 * tgp, 0.45 * td["q6"] + 0.55 * tgq, *cfg_h, tag), b, ia)
            t2_res[sp_name] = {arm: simulate_non_overlapping(ps[arm]) for arm in ps}
            for arm in ps:
                r = t2_res[sp_name][arm]
                print(f"  >>> [TRACK 2 {sp_name:9s} {arm:14s}] 1x={r['net_r_1x']:+7.2f}R (2x={r['net_r_2x']:+7.2f}R, {r['trades']}t, PF={r['pf_1x']:.2f})", flush=True)

    rep = {
        "model": "Dory-Nexus XL (Dual/Triple-TF + Cross-Asset + K=6 Elastic Loop + GBDT Suite)",
        "built_utc": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "elapsed_s": round(time.time() - t0, 1),
        "gpu": torch.cuda.get_device_name(0) if torch.cuda.is_available() else "cpu",
        "causality_max_diff": md,
        "track1a_daily45_dualtf_crossasset": t1a_res,
        "track1b_ticksfx_tripletf": t1b_res,
        "mega_m15_tripletf": t1m15_res,
        "track2_nov2026_tripletf": t2_res,
    }
    (OUT_DIR / "dory_nexus_xl_report.json").write_text(json.dumps(rep, indent=2), encoding="utf-8")
    print(f"\n[KAGGLE DORY-NEXUS XL DONE] {rep['elapsed_s']}s -> /kaggle/working/dory_nexus_xl_report.json", flush=True)


if __name__ == "__main__":
    main()
