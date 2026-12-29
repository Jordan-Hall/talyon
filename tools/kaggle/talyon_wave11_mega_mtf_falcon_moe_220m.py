#!/usr/bin/env python3
"""Wave 11 XL — Kaggle Flagship ~200M-Total / ~135M-Active Multi-Timeframe Mega-Falcon-MoE
(`NexusV12MegaMtfFalconMoE`): True Institutional 4-Timeframe Native Candle Streams
(M15 64-bar + H1 96-bar + H4 64-bar + D1/W1 64-bar with Deep 30-Year Back-Data & 45-Market Macro)
+ Dual-Branch Falcon-2 (per-channel plasticity) & Falcon-3 (B=4 bounded rehearsal) Fast Weight Attention
  (arXiv:2608.27763)
+ Hierarchical Cross-Timeframe Attention (M15 <-> H1 <-> H4 <-> D1/W1)
+ 5-Layer d=1024 Sparse SwiGLU MoE Transformer (2 shared + 8 routed experts, top-4 active!)
+ Deep Wide SwiGLU-Dory K=6 Loop (d=1024)
+ Multi-Horizon (12h/36h) + Clean-Path Win + Distributional QR-DQN 5-Quantiles + MFE/MAE
+ Multi-Family GBDT Stack (4-Depth LightGBM Huber + Q18 CVaR + MFE + HistGBM)
+ Model-Souped 2.47M-Param Pure-Rust `NexusV11EdgeXL` Student!

Engineered specifically to max out Kaggle accelerators cleanly without OOM:
  - Kaggle **TPU v5e-8** (`128 GB HBM`, `torch_xla` native `bfloat16`, fixed-batch zero-recompilation)
  - Kaggle **GPU T4 x2** (`30 GB VRAM`, `nn.DataParallel` + `fp16` AMP + gradient checkpointing)
  - Single-GPU fallback (`bfloat16`/`fp16` + gradient checkpointing + micro-batch grad accumulation)

Zero Benchmaxing & Strictly Causal:
  - Strict purged yearly walk-forward (`train: ts_exit < yr - 1`, `cal: yr - 1`, `test: yr`)
  - Automated 5-Stream `0.00e+00` Causality Gate (72f + M15 + H1 + H4 + D1/W1 back-data + Macro!)
  - Exact `0.00e+00` BUY<->SELL Sign-Equivariance across ALL 4 timeframe streams & output heads!
  - Strong anti-overfitting regularization for 200M scale: DropPath, Dropout 0.22, Weight Decay 2e-2,
    Feature Noise, 25% Modality Dropout, Recency Weighting (half-life 4.5y), and Weight EMA!
"""
from __future__ import annotations

import bisect
import collections
import copy
import dataclasses
import datetime as dt
import gc
import json
import math
import os
import pathlib
import struct
import time
import warnings
from typing import Any

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F
from torch.utils.checkpoint import checkpoint as grad_checkpoint
from sklearn.ensemble import HistGradientBoostingRegressor

warnings.filterwarnings("ignore")

try:
    import lightgbm as lgb
    HAS_LGB = True
except Exception:
    HAS_LGB = False

USE_XLA = False
_XLA_SYNC = None
USE_BF16_CUDA = False
N_GPUS = torch.cuda.device_count() if torch.cuda.is_available() else 0

if torch.cuda.is_available():
    DEVICE = torch.device("cuda")
    USE_BF16_CUDA = bool(torch.cuda.is_bf16_supported())
    USE_AMP = True
else:
    USE_AMP = False
    try:
        import torch_xla
        import torch_xla.core.xla_model as _xm
        _dev = torch_xla.device() if hasattr(torch_xla, "device") else _xm.xla_device()
        _sync = torch_xla.sync if hasattr(torch_xla, "sync") else _xm.mark_step
        _probe = torch.randn(16, 16, device=_dev, requires_grad=True)
        (_probe @ _probe.t()).sum().backward()
        _sync()
        DEVICE = _dev
        USE_XLA = True
        _XLA_SYNC = _sync
    except Exception as _xla_err:
        DEVICE = torch.device("cpu")
        if os.environ.get("PJRT_DEVICE") or os.environ.get("TPU_NAME"):
            print(f"  [Info] XLA probe fallback to CPU ({os.cpu_count()} cores): {_xla_err}", flush=True)


def _xla_sync() -> None:
    if USE_XLA and _XLA_SYNC is not None:
        _XLA_SYNC()


def _autocast_ctx():
    if USE_AMP:
        return torch.amp.autocast("cuda", dtype=(torch.bfloat16 if USE_BF16_CUDA else torch.float16), enabled=True)
    if USE_XLA:
        return torch.amp.autocast("xla", dtype=torch.bfloat16, enabled=True)
    return torch.amp.autocast("cpu", enabled=False)


_env_out = os.environ.get("WAVE11_OUT_DIR", "").strip()
if _env_out:
    OUT_DIR = pathlib.Path(_env_out)
    OUT_DIR.mkdir(parents=True, exist_ok=True)
else:
    OUT_DIR = pathlib.Path("/kaggle/working")
    if str(OUT_DIR).startswith("/kaggle") and pathlib.Path("/kaggle").exists():
        OUT_DIR.mkdir(parents=True, exist_ok=True)
    else:
        OUT_DIR = pathlib.Path("build/wave11_local")
        OUT_DIR.mkdir(parents=True, exist_ok=True)

FEAT_DIM = 72
M15_LEN, M15_CH = 64, 8     # 64 x M15 bars = 16 hours of intrabar execution structure!
H1_LEN, H1_CH = 96, 12      # 96 x H1 bars = 4 full trading days of session structure!
H4_LEN, H4_CH = 64, 8       # 64 x H4 bars = 10.6 trading days of swing legs!
D1_LEN, D1_CH = 64, 10      # 64 x D1 bars = 3 months daily + W1 + 200d/52w back-data + macro!
EXIT_FEAT_DIM = 12
N_QUANTILES = 5
QUANTILE_TAUS = (0.10, 0.25, 0.50, 0.75, 0.90)

SL_MULT = 1.60
TP_MULT = 3.20
HORIZON_BARS = 36

CRYPTO_SYMS = {"BTCUSD", "ETHUSD", "SOLUSD", "XRPUSD"}
FX_MAJOR_SYMS = {"EURUSD", "GBPUSD", "AUDUSD", "NZDUSD", "USDCHF", "USDCAD", "USDJPY", "EURGBP"}
JPY_CROSS_SYMS = {"USDJPY", "EURJPY", "GBPJPY", "AUDJPY"}
INDEX_SYMS = {"SPX500", "NAS100", "GER40", "US30", "UK100"}
METAL_OIL_SYMS = {"XAUUSD", "XAGUSD", "USOIL"}

CLUSTER_MAP: dict[str, str] = {
    "EURUSD": "FX_USD", "GBPUSD": "FX_USD", "AUDUSD": "FX_USD", "NZDUSD": "FX_USD",
    "USDCAD": "FX_USD", "USDCHF": "FX_USD", "EURGBP": "FX_USD",
    "USDJPY": "JPY", "EURJPY": "JPY", "GBPJPY": "JPY", "AUDJPY": "JPY",
    "BTCUSD": "CRYPTO", "ETHUSD": "CRYPTO", "SOLUSD": "CRYPTO", "XRPUSD": "CRYPTO",
    "SPX500": "INDICES", "NAS100": "INDICES", "GER40": "INDICES",
    "XAUUSD": "METALS", "XAGUSD": "METALS", "USOIL": "METALS",
}

PEER_MAP: dict[str, tuple[str, float, str, float]] = {
    "EURUSD": ("GBPUSD", 1.0, "USDJPY", -1.0), "GBPUSD": ("EURUSD", 1.0, "USDJPY", -1.0),
    "AUDUSD": ("NZDUSD", 1.0, "SPX500", 1.0),  "NZDUSD": ("AUDUSD", 1.0, "SPX500", 1.0),
    "USDJPY": ("EURJPY", 1.0, "EURUSD", -1.0), "USDCHF": ("EURUSD", -1.0, "USDJPY", 1.0),
    "USDCAD": ("USOIL", -1.0, "EURUSD", -1.0), "EURJPY": ("USDJPY", 1.0, "EURUSD", 1.0),
    "GBPJPY": ("USDJPY", 1.0, "GBPUSD", 1.0),  "AUDJPY": ("AUDUSD", 1.0, "USDJPY", 1.0),
    "EURGBP": ("EURUSD", 1.0, "GBPUSD", -1.0), "XAUUSD": ("XAGUSD", 1.0, "USDJPY", -1.0),
    "XAGUSD": ("XAUUSD", 1.0, "USDJPY", -1.0), "USOIL":  ("SPX500", 1.0, "USDCAD", -1.0),
    "SPX500": ("NAS100", 1.0, "GER40", 1.0),   "NAS100": ("SPX500", 1.0, "BTCUSD", 1.0),
    "GER40":  ("SPX500", 1.0, "EURUSD", 1.0),  "BTCUSD": ("ETHUSD", 1.0, "NAS100", 1.0),
    "ETHUSD": ("BTCUSD", 1.0, "NAS100", 1.0),  "SOLUSD": ("ETHUSD", 1.0, "BTCUSD", 1.0),
    "XRPUSD": ("BTCUSD", 1.0, "ETHUSD", 1.0),
}

# Exact symbol mapping into `daily_45markets.npz` for 30-year D1/W1 deep back-data alignment!
DAILY_BACKDATA_MAP: dict[str, str] = {
    "EURUSD": "EURUSD", "GBPUSD": "GBPUSD", "AUDUSD": "AUDUSD", "USDCAD": "USDCAD",
    "USDJPY": "USDJPY", "EURJPY": "EURJPY", "GBPJPY": "GBPJPY", "BTCUSD": "BTCUSD",
    "ETHUSD": "ETHUSD", "SOLUSD": "SOLUSD", "SPX500": "SPX", "NAS100": "NDX",
    "GER40": "DAX", "XAUUSD": "GOLD", "XAGUSD": "SILVER", "USOIL": "OIL",
}

SIGN_MASK_72 = np.array([
    -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1,  1, -1,  1,
     1,  1, -1, -1, -1,  1,
    -1, -1, -1, -1, -1,  1,
    -1, -1, -1, -1, -1,  1,
    -1, -1, -1, -1, -1, -1,  1,  1,
    -1, -1, -1,  1, -1, -1,
    -1, -1, -1, -1, -1, -1, -1, -1,  1, -1,
     1,  1,  1,  1,  1,  1,  1,  1,
     1,  1,  1,  1,  1,  1,
], dtype=np.float32)

# Sign masks for all 4 native timeframe streams (directional channels = -1, unsigned vol/spread = +1)
M15_SIGN_8 = np.array([-1, -1, -1, 1, 1, -1, 1, 1], dtype=np.float32)
H1_SIGN_12 = np.array([-1, -1, -1, 1, 1, -1, 1, 1, -1, -1, -1, -1], dtype=np.float32)
H4_SIGN_8  = np.array([-1, -1, -1, -1, -1, 1, -1, 1], dtype=np.float32)
D1_SIGN_10 = np.array([-1, -1, -1, -1, -1, 1, -1, -1, 1, 1], dtype=np.float32)

FEAT_GROUPS: list[tuple[int, int]] = [
    (0, 16), (16, 22), (22, 28), (28, 34), (34, 42),
    (42, 48), (48, 58), (58, 66), (66, 72),
]


# ------------------------------------------------------------------ 1. Strictly Causal Math & 4-Timeframe Back-Data Builders

def _ema_1d(x: np.ndarray, span: int) -> np.ndarray:
    a = 2.0 / (span + 1.0); out = np.empty_like(x, dtype=np.float64); out[0] = x[0]
    for i in range(1, len(x)): out[i] = a * x[i] + (1.0 - a) * out[i - 1]
    return out


def _roll_mean(x: np.ndarray, w: int) -> np.ndarray:
    cs = np.concatenate(([0.0], np.cumsum(x, dtype=np.float64)))
    idx = np.arange(len(x)); lo = np.maximum(0, idx - w + 1)
    return (cs[idx + 1] - cs[lo]) / (idx - lo + 1)


def _roll_std(x: np.ndarray, w: int) -> np.ndarray:
    m = _roll_mean(x, w); m2 = _roll_mean(x * x, w)
    return np.sqrt(np.maximum(m2 - m * m, 1e-12))


def _roll_max(x: np.ndarray, w: int) -> np.ndarray:
    n = len(x); out = np.empty(n, dtype=np.float64)
    for i in range(n): out[i] = np.max(x[max(0, i - w + 1) : i + 1])
    return out


def _roll_min(x: np.ndarray, w: int) -> np.ndarray:
    n = len(x); out = np.empty(n, dtype=np.float64)
    for i in range(n): out[i] = np.min(x[max(0, i - w + 1) : i + 1])
    return out


def _causal_rsi(c: np.ndarray, period: int) -> np.ndarray:
    dc = np.diff(c, prepend=c[0])
    ag = _ema_1d(np.maximum(dc, 0.0), period); al = _ema_1d(np.maximum(-dc, 0.0), period)
    return ((ag / np.maximum(ag + al, 1e-12)) - 0.5) * 2.0


def _causal_fracdiff(log_c: np.ndarray, d: float = 0.40, width: int = 16) -> np.ndarray:
    w = [1.0]
    for k in range(1, width): w.append(-w[-1] * (d - k + 1.0) / k)
    wa = np.array(w, dtype=np.float64); out = np.zeros(len(log_c), dtype=np.float64)
    for k in range(width):
        if k == 0: out += wa[k] * log_c
        else: out[k:] += wa[k] * log_c[:-k]
    out[:width] = 0.0
    return out


def _causal_levy_area(dx: np.ndarray, dy: np.ndarray, w: int) -> np.ndarray:
    n = len(dx); sx = np.cumsum(dx); sy = np.cumsum(dy)
    sx_p = np.concatenate(([0.0], sx[:-1])); sy_p = np.concatenate(([0.0], sy[:-1]))
    c_a = np.concatenate(([0.0], np.cumsum(sx_p * dy - sy_p * dx)))
    c_dx = np.concatenate(([0.0], np.cumsum(dx))); c_dy = np.concatenate(([0.0], np.cumsum(dy)))
    idx = np.arange(n); lo = np.maximum(0, idx - w + 1)
    sxb = np.where(lo > 0, sx[np.maximum(lo - 1, 0)], 0.0)
    syb = np.where(lo > 0, sy[np.maximum(lo - 1, 0)], 0.0)
    raw = 0.5 * ((c_a[idx + 1] - c_a[lo]) - sxb * (c_dy[idx + 1] - c_dy[lo]) + syb * (c_dx[idx + 1] - c_dx[lo]))
    return np.clip(raw / math.sqrt(float(w)), -4.0, 4.0)


def _build_htf_stream_causal(ts, o, h, l, c, bucket_sec: int, prefix_bars: int = 14):
    """Builds BOTH aligned 6f tabular features AND the native closed-bar HTF stream + causal index map!"""
    n = len(ts); buckets = ts // bucket_sec
    _, first_idx = np.unique(buckets, return_index=True)
    m = len(first_idx)
    bh_o = np.empty(m); bh_h = np.empty(m); bh_l = np.empty(m); bh_c = np.empty(m); bh_b = np.empty(m, dtype=np.int64)
    for k in range(m):
        s = first_idx[k]; e = first_idx[k + 1] if k + 1 < m else n
        bh_b[k] = buckets[s]; bh_o[k] = o[s]; bh_h[k] = np.max(h[s:e]); bh_l[k] = np.min(l[s:e]); bh_c[k] = c[e - 1]
    prev_c = np.concatenate(([bh_c[0]], bh_c[:-1]))
    tr = np.maximum(bh_h - bh_l, np.maximum(np.abs(bh_h - prev_c), np.abs(bh_l - prev_c)))
    atr = np.maximum(_ema_1d(tr, prefix_bars), 1e-9)
    r1 = np.clip((bh_c - prev_c) / atr, -5.0, 5.0)
    c4 = np.concatenate((np.full(4, bh_c[0]), bh_c[:-4]))
    r4 = np.clip((bh_c - c4) / (atr * 2.0), -5.0, 5.0)
    ema12 = _ema_1d(bh_c, 12); ema26 = _ema_1d(bh_c, 26)
    ema_d = np.clip((ema12 - ema26) / atr, -4.0, 4.0)
    rsi = _causal_rsi(bh_c, 14)
    hh20 = _roll_max(bh_h, 20); ll20 = _roll_min(bh_l, 20)
    pos20 = np.clip(((bh_c - ll20) / np.maximum(hh20 - ll20, 1e-9)) * 2.0 - 1.0, -1.0, 1.0)
    sqz = np.clip(np.log(np.maximum(atr / np.maximum(_ema_1d(atr, 50), 1e-9), 0.15)), -1.5, 1.5)
    body = np.clip((bh_c - bh_o) / atr, -3.0, 3.0)
    rng_a = np.clip((bh_h - bh_l) / atr, 0.0, 5.0)

    htf6 = np.column_stack([r1, r4, ema_d, rsi, pos20, sqz]).astype(np.float32)
    stream8 = np.column_stack([r1, r4, ema_d, rsi, pos20, sqz, body, rng_a]).astype(np.float32)
    # Strictly completed previous bucket only (`bh_b < buckets[t]`) -> zero intra-bucket leak!
    b_idx = (np.searchsorted(bh_b, buckets, side="left") - 1).astype(np.int64)
    out6 = np.zeros((n, 6), dtype=np.float32)
    valid = b_idx >= 0; out6[valid] = htf6[b_idx[valid]]
    return out6, stream8, b_idx


def _build_m15_stream_and_micro(h1_ts, atr14, m15_dict):
    """Builds BOTH 6f H1-aligned M15 micro summary AND native closed-bar 8ch M15 sequence + causal map!"""
    n = len(h1_ts); out6 = np.zeros((n, 6), dtype=np.float32)
    if not m15_dict or len(m15_dict.get("ts", [])) < 80:
        return out6, np.zeros((M15_LEN + 2, M15_CH), dtype=np.float32), np.full(n, -1, dtype=np.int64)
    mts = np.asarray(m15_dict["ts"], dtype=np.int64)
    mo = np.asarray(m15_dict["o"], dtype=np.float64); mh = np.asarray(m15_dict["h"], dtype=np.float64)
    ml = np.asarray(m15_dict["l"], dtype=np.float64); mc = np.asarray(m15_dict["c"], dtype=np.float64)
    mtk = np.asarray(m15_dict["tick_count"], dtype=np.float64)
    mcvd = np.asarray(m15_dict["tick_cvd"], dtype=np.float64)
    mspr = np.maximum(np.asarray(m15_dict["median_spread"], dtype=np.float64), 0.0)

    # Native M15 8-channel stream (strictly causal on M15 timeline)
    prev_c = np.concatenate(([mc[0]], mc[:-1]))
    tr = np.maximum(mh - ml, np.maximum(np.abs(mh - prev_c), np.abs(ml - prev_c)))
    matr = np.maximum(_ema_1d(tr, 20), 1e-9); matr_s = np.maximum(_ema_1d(tr, 80), 1e-9)
    mr1 = np.clip((mc - prev_c) / matr, -5.0, 5.0)
    mbody = np.clip((mc - mo) / matr, -3.0, 3.0)
    mwick = np.clip(((np.minimum(mo, mc) - ml) - (mh - np.maximum(mo, mc))) / matr, -3.0, 3.0)
    mrng = np.clip((mh - ml) / matr, 0.0, 5.0)
    mvol = np.clip(np.log(np.maximum(mtk / np.maximum(_roll_mean(mtk, 32), 1.0), 0.1)), -2.0, 2.0)
    mcvdn = np.clip(mcvd / np.maximum(mtk, 1.0), -1.0, 1.0)
    mspr_a = np.clip(mspr / matr, 0.0, 1.5)
    msqz = np.clip(np.log(np.maximum(matr / matr_s, 0.15)), -1.5, 1.5)
    m15_stream8 = np.nan_to_num(np.column_stack([mr1, mbody, mwick, mrng, mvol, mcvdn, mspr_a, msqz]), nan=0.0, posinf=0.0, neginf=0.0).astype(np.float32)

    h1_b = h1_ts // 3600; m15_b = mts // 3600
    starts = np.searchsorted(m15_b, h1_b, side="left"); ends = np.searchsorted(m15_b, h1_b, side="right")
    # Last M15 bar strictly inside or before this closed H1 bar (end - 1)
    m15_end_idx = np.where(ends > 0, ends - 1, -1).astype(np.int64)
    for i in range(n):
        s = int(starts[i]); e = int(ends[i])
        if e <= s: continue
        a = max(float(atr14[i]), 1e-9); k = e - s
        if k >= 2:
            mid = s + k // 2; r_early = (mc[mid - 1] - mo[s]) / a; r_late = (mc[e - 1] - mo[mid]) / a; accel = r_late - r_early
        else:
            r_late = (mc[e - 1] - mo[s]) / a; accel = 0.0
        cvd_s = np.sum(mcvd[s:e]); tk_s = max(float(np.sum(mtk[s:e])), 1.0)
        hi_bar = float(np.max(mh[s:e])); lo_bar = float(np.min(ml[s:e]))
        rng_sum = float(np.sum(np.maximum(mh[s:e] - ml[s:e], 1e-12)))
        eff = (mc[e - 1] - mo[s]) / max(rng_sum, 1e-9)
        up_rej = (hi_bar - max(mo[s], mc[e - 1])) / a; dn_rej = (min(mo[s], mc[e - 1]) - lo_bar) / a
        spr_d = (mspr[e - 1] - mspr[s]) / a
        out6[i, 0] = np.clip(r_late, -4.0, 4.0); out6[i, 1] = np.clip(accel, -4.0, 4.0)
        out6[i, 2] = np.clip(cvd_s / tk_s, -1.0, 1.0); out6[i, 3] = np.clip(eff, -1.0, 1.0)
        out6[i, 4] = np.clip(dn_rej - up_rej, -3.0, 3.0); out6[i, 5] = np.clip(spr_d, -1.5, 1.5)
    return out6, m15_stream8, m15_end_idx


def _build_d1_backdata_stream(sym: str, h1_ts: np.ndarray, d1_h1_stream8: np.ndarray, d1_h1_idx: np.ndarray, daily_raw: dict[str, dict[str, np.ndarray]]):
    """Builds a rich 10-channel D1 + W1 + 200-day/52-week deep back-data stream (`ts_d1 <= h1_ts - 86_400`)!
    Prefers 30-year `daily_45markets.npz` history when available (so 200d EMA & 52w range are warmed up
    even on day 1 of 2016!), gracefully falling back to H1-resampled D1 otherwise."""
    mapped = DAILY_BACKDATA_MAP.get(sym, sym)
    if mapped in daily_raw and len(daily_raw[mapped]["ts"]) >= 120:
        dd = daily_raw[mapped]
        dts = dd["ts"]; do = dd["o"]; dh = dd["h"]; dl = dd["l"]; dc = dd["c"]
        prev_c = np.concatenate(([dc[0]], dc[:-1]))
        tr = np.maximum(dh - dl, np.maximum(np.abs(dh - prev_c), np.abs(dl - prev_c)))
        atr = np.maximum(_ema_1d(tr, 14), 1e-9); atr50 = np.maximum(_ema_1d(tr, 50), 1e-9)
        r1 = np.clip((dc - prev_c) / atr, -5.0, 5.0)
        c5 = np.concatenate((np.full(5, dc[0]), dc[:-5]))
        r5 = np.clip((dc - c5) / (atr * 2.24), -5.0, 5.0)                 # Weekly (W1) return!
        ema12 = _ema_1d(dc, 12); ema26 = _ema_1d(dc, 26); ema200 = _ema_1d(dc, 200)
        ema_d = np.clip((ema12 - ema26) / atr, -4.0, 4.0)
        ema200_d = np.clip((dc - ema200) / (atr * 8.0), -4.0, 4.0)        # 200-day deep back-data regime!
        rsi = _causal_rsi(dc, 14)
        sqz = np.clip(np.log(np.maximum(atr / atr50, 0.15)), -1.5, 1.5)
        hh20 = _roll_max(dh, 20); ll20 = _roll_min(dl, 20)
        pos20 = np.clip(((dc - ll20) / np.maximum(hh20 - ll20, 1e-9)) * 2.0 - 1.0, -1.0, 1.0)
        hh252 = _roll_max(dh, 252); ll252 = _roll_min(dl, 252)
        pos252 = np.clip(((dc - ll252) / np.maximum(hh252 - ll252, 1e-9)) * 2.0 - 1.0, -1.0, 1.0)  # 52-week percentile!
        rng_a = np.clip((dh - dl) / atr, 0.0, 5.0)
        vol_pct = np.clip((atr - _roll_mean(atr, 252)) / np.maximum(_roll_std(atr, 252), 1e-6), -3.0, 3.0)
        stream10 = np.nan_to_num(np.column_stack([r1, r5, ema_d, rsi, pos20, sqz, ema200_d, pos252, rng_a, vol_pct]), nan=0.0, posinf=0.0, neginf=0.0).astype(np.float32)
        # Strictly closed prior calendar day (`ts_d1 <= h1_ts - 86_400`) -> zero timezone leak!
        idx = (np.searchsorted(dts, h1_ts - 86_400, side="right") - 1).astype(np.int64)
        return stream10, idx
    # Fallback: pad H1-derived D1 stream8 to 10 channels
    pad2 = np.zeros((len(d1_h1_stream8), 2), dtype=np.float32)
    return np.concatenate([d1_h1_stream8, pad2], axis=1), d1_h1_idx


def load_daily_archive_and_macro(macro_npz_path: pathlib.Path | None):
    daily_raw: dict[str, dict[str, np.ndarray]] = {}
    if macro_npz_path is None or not macro_npz_path.is_file():
        return daily_raw, {}
    z = np.load(macro_npz_path, allow_pickle=False)
    for sym in sorted({k.split("__")[0] for k in z.files if "__ts" in k}):
        if f"{sym}__c" not in z.files: continue
        ts = np.asarray(z[f"{sym}__ts"], dtype=np.int64)
        o = np.asarray(z[f"{sym}__o"], dtype=np.float64); h = np.asarray(z[f"{sym}__h"], dtype=np.float64)
        l = np.asarray(z[f"{sym}__l"], dtype=np.float64); c = np.asarray(z[f"{sym}__c"], dtype=np.float64)
        ord_i = np.argsort(ts); ts, o, h, l, c = ts[ord_i], o[ord_i], h[ord_i], l[ord_i], c[ord_i]
        _, ui = np.unique(ts, return_index=True)
        daily_raw[sym] = {"ts": ts[ui], "o": o[ui], "h": h[ui], "l": l[ui], "c": np.maximum(c[ui], 1e-9)}

    def _r_k(c: np.ndarray, k: int) -> np.ndarray:
        lc = np.log(c); prev = np.concatenate((np.full(k, lc[0]), lc[:-k]))
        sd = np.maximum(_roll_std(np.diff(lc, prepend=lc[0]), 60), 1e-4) * math.sqrt(float(k))
        return np.clip((lc - prev) / sd, -4.0, 4.0)

    out = {}
    if "VIX" in daily_raw:
        ts, c = daily_raw["VIX"]["ts"], daily_raw["VIX"]["c"]; lc = np.log(c)
        out["vix_z"] = (ts, np.clip((lc - _roll_mean(lc, 60)) / np.maximum(_roll_std(lc, 60), 1e-3), -4.0, 4.0))
        out["vix_r5"] = (ts, _r_k(c, 5))
    if "DXY" in daily_raw: out["dxy_r5"] = (daily_raw["DXY"]["ts"], _r_k(daily_raw["DXY"]["c"], 5))
    if "TNX" in daily_raw: out["tnx_r10"] = (daily_raw["TNX"]["ts"], _r_k(daily_raw["TNX"]["c"], 10))
    if "SPX" in daily_raw: out["spx_r10"] = (daily_raw["SPX"]["ts"], _r_k(daily_raw["SPX"]["c"], 10))
    if "HYG" in daily_raw and "TLT" in daily_raw:
        ht, hc = daily_raw["HYG"]["ts"], daily_raw["HYG"]["c"]; tt, tc = daily_raw["TLT"]["ts"], daily_raw["TLT"]["c"]
        ti = np.clip(np.searchsorted(tt, ht, side="right") - 1, 0, len(tt) - 1)
        out["hyg_tlt_r10"] = (ht, _r_k(hc / tc[ti], 10))
    if "GOLD" in daily_raw and "OIL" in daily_raw:
        gt, gc = daily_raw["GOLD"]["ts"], daily_raw["GOLD"]["c"]; ot, oc = daily_raw["OIL"]["ts"], daily_raw["OIL"]["c"]
        oi = np.clip(np.searchsorted(ot, gt, side="right") - 1, 0, len(ot) - 1)
        out["gold_oil_r10"] = (gt, _r_k(gc / oc[oi], 10))
    disp_syms = [s for s in ("SPX", "NDX", "DAX", "GOLD", "OIL", "DXY", "EURUSD", "USDJPY", "BTCUSD") if s in daily_raw]
    if len(disp_syms) >= 4 and "SPX" in daily_raw:
        ts_b = daily_raw["SPX"]["ts"]; mat = []
        for s in disp_syms:
            ri = _r_k(daily_raw[s]["c"], 5); idx = np.clip(np.searchsorted(daily_raw[s]["ts"], ts_b, side="right") - 1, 0, len(daily_raw[s]["ts"]) - 1)
            mat.append(ri[idx])
        disp = np.std(np.vstack(mat), axis=0)
        out["macro_disp"] = (ts_b, np.clip((disp - _roll_mean(disp, 60)) / np.maximum(_roll_std(disp, 60), 1e-3), -3.0, 4.0))
    return daily_raw, out


def align_macro_to_h1(h1_ts: np.ndarray, macro_table: dict[str, tuple[np.ndarray, np.ndarray]]) -> np.ndarray:
    n = len(h1_ts); out = np.zeros((n, 8), dtype=np.float32)
    if not macro_table: return out
    cutoff = h1_ts - 86_400
    for col, key in enumerate(("vix_z", "vix_r5", "dxy_r5", "tnx_r10", "hyg_tlt_r10", "spx_r10", "gold_oil_r10", "macro_disp")):
        if key not in macro_table: continue
        d_ts, d_val = macro_table[key]; idx = np.searchsorted(d_ts, cutoff, side="right") - 1
        valid = idx >= 0; out[valid, col] = d_val[idx[valid]].astype(np.float32)
    return out


def compute_exact_multi_horizon_labels(o, h, l, c, spr, atr14, ts):
    n = len(c); st = max(250, H1_LEN + 2); en = n - HORIZON_BARS - 2; m = max(0, en - st)
    lr1 = np.zeros(m, dtype=np.float32); lr2 = np.zeros(m, dtype=np.float32)
    sr1 = np.zeros(m, dtype=np.float32); sr2 = np.zeros(m, dtype=np.float32)
    lmfe = np.zeros(m, dtype=np.float32); lmae = np.zeros(m, dtype=np.float32)
    smfe = np.zeros(m, dtype=np.float32); smae = np.zeros(m, dtype=np.float32)
    lr12 = np.zeros(m, dtype=np.float32); sr12 = np.zeros(m, dtype=np.float32)
    lcln = np.zeros(m, dtype=np.float32); scln = np.zeros(m, dtype=np.float32)
    ts_ex = np.zeros(m, dtype=np.int64); rr_nom = TP_MULT / SL_MULT
    for k in range(m):
        i = st + k; rk = max(SL_MULT * atr14[i], 1e-9); ent = o[i + 1]; sp_e = spr[i + 1]
        hi_s = h[i + 1 : i + HORIZON_BARS + 1]; lo_s = l[i + 1 : i + HORIZON_BARS + 1]
        lmfe[k] = float(np.clip((np.max(hi_s) - ent) / rk, 0.0, 4.0)); lmae[k] = float(np.clip((ent - np.min(lo_s)) / rk, 0.0, 3.0))
        smfe[k] = float(np.clip((ent - np.min(lo_s)) / rk, 0.0, 4.0)); smae[k] = float(np.clip((np.max(hi_s) - ent) / rk, 0.0, 3.0))
        j12 = i + 12; c12_cost = (sp_e + spr[j12]) / rk
        lr12[k] = float(np.clip((c[j12] - ent) / rk - c12_cost, -2.0, 2.5))
        sr12[k] = float(np.clip((ent - c[j12]) / rk - c12_cost, -2.0, 2.5))

        sl_l = ent - rk; tp_l = ent + rr_nom * rk; g_l = (c[i + HORIZON_BARS] - ent) / rk; ex_l = i + HORIZON_BARS
        l_clean = 0.0; lcd = False
        for step_k, j in enumerate(range(i + 1, i + HORIZON_BARS + 1), start=1):
            if not lcd:
                if (ent - l[j]) / rk >= 0.55: l_clean = 0.0; lcd = True
                elif (h[j] - ent) / rk >= 1.50: l_clean = 1.0; lcd = True
            if step_k >= 2 and o[j] <= sl_l: g_l = (o[j] - ent) / rk; ex_l = j; break
            if l[j] <= sl_l: g_l = -1.0; ex_l = j; break
            if step_k >= 2 and o[j] >= tp_l: g_l = (o[j] - ent) / rk; ex_l = j; break
            if h[j] >= tp_l: g_l = rr_nom; ex_l = j; break
        c1 = 0.5 * (sp_e + spr[ex_l]) / rk; lr1[k] = g_l - c1; lr2[k] = g_l - 2.0 * c1; lcln[k] = l_clean

        sl_s = ent + rk; tp_s = ent - rr_nom * rk; g_s = (ent - c[i + HORIZON_BARS]) / rk; ex_s = i + HORIZON_BARS
        s_clean = 0.0; scd = False
        for step_k, j in enumerate(range(i + 1, i + HORIZON_BARS + 1), start=1):
            if not scd:
                if (h[j] - ent) / rk >= 0.55: s_clean = 0.0; scd = True
                elif (ent - l[j]) / rk >= 1.50: s_clean = 1.0; scd = True
            if step_k >= 2 and o[j] >= sl_s: g_s = (ent - o[j]) / rk; ex_s = j; break
            if h[j] >= sl_s: g_s = -1.0; ex_s = j; break
            if step_k >= 2 and o[j] <= tp_s: g_s = (ent - o[j]) / rk; ex_s = j; break
            if l[j] <= tp_s: g_s = rr_nom; ex_s = j; break
        c1s = 0.5 * (sp_e + spr[ex_s]) / rk; sr1[k] = g_s - c1s; sr2[k] = g_s - 2.0 * c1s; scln[k] = s_clean
        ts_ex[k] = ts[max(ex_l, ex_s)]
    return st, en, lr1, lr2, sr1, sr2, lmfe, lmae, smfe, smae, lr12, sr12, lcln, scln, ts_ex


def build_symbol_base_panel(sym, ts, o, h, l, c, tk, spr, cvd, m15_dict, daily_raw, macro_table):
    n = len(c)
    if n < 350: return None
    ts = np.asarray(ts, dtype=np.int64); o = np.asarray(o, dtype=np.float64); h = np.asarray(h, dtype=np.float64)
    l = np.asarray(l, dtype=np.float64); c = np.asarray(c, dtype=np.float64); tk = np.asarray(tk, dtype=np.float64)
    spr = np.maximum(np.asarray(spr, dtype=np.float64), 0.0); cvd = np.asarray(cvd, dtype=np.float64)
    prev_c = np.concatenate(([c[0]], c[:-1]))
    tr = np.maximum(h - l, np.maximum(np.abs(h - prev_c), np.abs(l - prev_c)))
    atr14 = np.maximum(_ema_1d(tr, 14), 1e-9); atr50 = np.maximum(_ema_1d(tr, 50), 1e-9)

    r1 = np.clip((c - prev_c) / atr14, -5.0, 5.0)
    r3 = np.clip((c - np.concatenate((np.full(3, c[0]), c[:-3]))) / (atr14 * 1.73), -5.0, 5.0)
    r8 = np.clip((c - np.concatenate((np.full(8, c[0]), c[:-8]))) / (atr14 * 2.83), -5.0, 5.0)
    r24 = np.clip((c - np.concatenate((np.full(24, c[0]), c[:-24]))) / (atr14 * 4.90), -5.0, 5.0)
    r72 = np.clip((c - np.concatenate((np.full(72, c[0]), c[:-72]))) / (atr14 * 8.49), -5.0, 5.0)
    ema12 = _ema_1d(c, 12); ema26 = _ema_1d(c, 26); ema50 = _ema_1d(c, 50); ema200 = _ema_1d(c, 200)
    ema_fast = np.clip((ema12 - ema26) / atr14, -4.0, 4.0); ema_slow = np.clip((ema50 - ema200) / atr14, -4.0, 4.0)
    rsi14 = _causal_rsi(c, 14); rsi28 = _causal_rsi(c, 28)
    hh24 = _roll_max(h, 24); ll24 = _roll_min(l, 24); pos24 = np.clip(((c - ll24) / np.maximum(hh24 - ll24, 1e-9)) * 2.0 - 1.0, -1.0, 1.0)
    hh120 = _roll_max(h, 120); ll120 = _roll_min(l, 120); pos120 = np.clip(((c - ll120) / np.maximum(hh120 - ll120, 1e-9)) * 2.0 - 1.0, -1.0, 1.0)
    body = np.clip((c - o) / atr14, -3.0, 3.0); wick_imb = np.clip(((np.minimum(o, c) - l) - (h - np.maximum(o, c))) / atr14, -3.0, 3.0)
    atr_sqz = np.clip(np.log(np.maximum(atr14 / atr50, 0.15)), -1.5, 1.5)
    z24 = np.clip((c - _roll_mean(c, 24)) / np.maximum(_roll_std(c, 24), 1e-9), -4.0, 4.0)
    vol_r = np.clip(np.log(np.maximum(tk / np.maximum(_roll_mean(tk, 24), 1.0), 0.1)), -2.0, 2.0)

    spr_atr = np.clip(spr / atr14, 0.0, 1.5); spr_med = np.maximum(_ema_1d(spr, 72), 1e-9)
    spr_spike = np.clip(spr / spr_med, 0.0, 5.0); cvd_n = np.clip(cvd / np.maximum(tk, 1.0), -1.0, 1.0)
    cvd_ma6 = np.clip(_roll_mean(cvd_n, 6), -1.0, 1.0); cvd_div = np.clip(cvd_n - np.tanh(r1), -2.0, 2.0)
    rng_atr = np.clip((h - l) / atr14, 0.0, 5.0)

    h4_f, h4_stream8, h4_idx = _build_htf_stream_causal(ts, o, h, l, c, 14_400, 14)
    d1_f, d1_h1_stream8, d1_h1_idx = _build_htf_stream_causal(ts, o, h, l, c, 86_400, 14)
    d1_stream10, d1_idx = _build_d1_backdata_stream(sym, ts, d1_h1_stream8, d1_h1_idx, daily_raw)

    log_c = np.log(np.maximum(c, 1e-9)); fd = _causal_fracdiff(log_c, d=0.40, width=16)
    fd_z = np.clip((fd - _roll_mean(fd, 96)) / np.maximum(_roll_std(fd, 96), 1e-6), -4.0, 4.0)
    fd_slope = np.clip(fd_z - np.concatenate(([0.0, 0.0, 0.0], fd_z[:-3])), -4.0, 4.0)
    levy_v8 = _causal_levy_area(r1, vol_r, 8); levy_c16 = _causal_levy_area(r1, cvd_n, 16)
    mom_acc = np.clip(r3 - 0.5 * r8, -4.0, 4.0); mtf_align = np.clip(np.sign(ema_fast) * h4_f[:, 2] + np.sign(h4_f[:, 2]) * d1_f[:, 2], -4.0, 4.0)
    hr = ((ts // 3600) % 24).astype(np.float64); hr_sin = np.sin(2.0 * math.pi * hr / 24.0); hr_cos = np.cos(2.0 * math.pi * hr / 24.0)
    m15_f, m15_stream8, m15_idx = _build_m15_stream_and_micro(ts, atr14, m15_dict)
    macro_8 = align_macro_to_h1(ts, macro_table)

    spr2x_r_full = (2.0 * spr) / np.maximum(SL_MULT * atr14, 1e-9)
    causal_spr_ema = np.maximum(_ema_1d(spr2x_r_full, 240), 0.01)
    ctx_6 = np.column_stack([
        np.full(n, 1.0 if sym in FX_MAJOR_SYMS else 0.0), np.full(n, 1.0 if sym in JPY_CROSS_SYMS else 0.0),
        np.full(n, 1.0 if sym in CRYPTO_SYMS else 0.0), np.full(n, 1.0 if sym in INDEX_SYMS else 0.0),
        np.full(n, 1.0 if sym in METAL_OIL_SYMS else 0.0), np.clip(np.log(causal_spr_ema / 0.08), -2.0, 2.5),
    ]).astype(np.float32)

    X48 = np.column_stack([
        r1, r3, r8, r24, r72, ema_fast, ema_slow, rsi14, rsi28, pos24, pos120, body, wick_imb, atr_sqz, z24, vol_r,
        spr_atr, spr_spike, cvd_n, cvd_ma6, cvd_div, rng_atr, h4_f, d1_f,
        fd_z, fd_slope, levy_v8, levy_c16, mom_acc, mtf_align, hr_sin, hr_cos, m15_f,
    ]).astype(np.float32)
    seq8 = np.column_stack([r1, body, wick_imb, rng_atr, vol_r, cvd_n, spr_atr, atr_sqz]).astype(np.float32)

    st, en, lr1, lr2, sr1, sr2, lmfe, lmae, smfe, smae, lr12, sr12, lcln, scln, ts_ex = compute_exact_multi_horizon_labels(o, h, l, c, spr, atr14, ts)
    if en <= st: return None
    return {
        "sym": sym, "start": st, "end": en,
        "ts_full": ts, "o_full": o, "h_full": h, "l_full": l, "c_full": c, "spr_full": spr, "atr14_full": atr14,
        "ts": ts[st:en], "ts_exit": ts_ex,
        "spr2x_r": spr2x_r_full[st:en].astype(np.float32), "spr_spike": spr_spike[st:en].astype(np.float32),
        "X48_full": X48, "macro8_full": macro_8, "ctx6_full": ctx_6, "seq8_full": seq8,
        "m15_late_full": m15_f[:, 0].astype(np.float32), "h4_emad_full": h4_f[:, 2].astype(np.float32),
        "r1_full": r1, "r4_full": r3, "atr_sqz_full": atr_sqz, "ema_d_full": ema_fast,
        "m15_stream": m15_stream8, "m15_idx_full": m15_idx,
        "h4_stream": h4_stream8, "h4_idx_full": h4_idx,
        "d1_stream": d1_stream10, "d1_idx_full": d1_idx,
        "lr1": lr1, "lr2": lr2, "sr1": sr1, "sr2": sr2,
        "lmfe": lmfe, "lmae": lmae, "smfe": smfe, "smae": smae,
        "lr12": lr12, "sr12": sr12, "lcln": lcln, "scln": scln,
    }


def enrich_cross_asset_synchronous(panels: dict[str, dict[str, Any]]) -> None:
    if not panels: return
    all_ts = np.unique(np.concatenate([d["ts_full"] for d in panels.values()]))
    n_g = len(all_ts); sum_r1 = np.zeros(n_g); sum_tr = np.zeros(n_g); cnt_g = np.zeros(n_g)
    r1_m = np.zeros((len(panels), n_g)); act_m = np.zeros((len(panels), n_g), dtype=bool)
    for k, d in enumerate(panels.values()):
        idx = np.searchsorted(all_ts, d["ts_full"])
        sum_r1[idx] += d["r1_full"]; sum_tr[idx] += np.sign(d["ema_d_full"]); cnt_g[idx] += 1.0
        r1_m[k, idx] = d["r1_full"]; act_m[k, idx] = True
    mean_r1 = sum_r1 / np.maximum(cnt_g, 1.0); mean_tr = sum_tr / np.maximum(cnt_g, 1.0)
    disp_r1 = np.sqrt(np.maximum(np.sum(np.where(act_m, (r1_m - mean_r1[None, :]) ** 2, 0.0), axis=0) / np.maximum(cnt_g, 1.0), 0.0))

    for sym, d in panels.items():
        ts_s = d["ts_full"]; n = len(ts_s); p1_n, p1_sg, p2_n, p2_sg = PEER_MAP.get(sym, ("", 1.0, "", 1.0))
        def _al(pname: str, sg: float):
            if pname not in panels: return np.zeros(n), np.zeros(n)
            pd = panels[pname]; idx = np.searchsorted(pd["ts_full"], ts_s, side="right") - 1
            v = idx >= 0; r1p = np.zeros(n); r4p = np.zeros(n)
            r1p[v] = sg * pd["r1_full"][idx[v]]; r4p[v] = sg * pd["r4_full"][idx[v]]
            return r1p, r4p
        p1_r1, p1_r4 = _al(p1_n, p1_sg); p2_r1, p2_r4 = _al(p2_n, p2_sg)
        g_idx = np.searchsorted(all_ts, ts_s)
        cross_10 = np.column_stack([
            p1_r1, p1_r4, np.clip(p1_r1 - d["r1_full"], -4.0, 4.0), _causal_levy_area(p1_r1, d["r1_full"], 16),
            p2_r1, p2_r4, np.clip(p2_r1 - d["r1_full"], -4.0, 4.0), _causal_levy_area(p2_r1, d["r1_full"], 16),
            np.clip(disp_r1[g_idx], 0.0, 4.0), np.clip(mean_tr[g_idx], -1.0, 1.0),
        ]).astype(np.float32)
        X72 = np.nan_to_num(np.concatenate([d["X48_full"], cross_10, d["macro8_full"], d["ctx6_full"]], axis=1), nan=0.0, posinf=0.0, neginf=0.0).astype(np.float32)
        h1_seq12 = np.nan_to_num(np.column_stack([d["seq8_full"], d["m15_late_full"], p1_r1.astype(np.float32), p2_r1.astype(np.float32), d["h4_emad_full"]]), nan=0.0, posinf=0.0, neginf=0.0).astype(np.float32)
        st, en = d["start"], d["end"]; d["X_full"] = X72; d["X"] = X72[st:en]; d["h1_stream"] = h1_seq12
    for d in panels.values():
        del d["X48_full"], d["macro8_full"], d["ctx6_full"], d["seq8_full"], d["m15_late_full"], d["h4_emad_full"], d["r1_full"], d["r4_full"], d["atr_sqz_full"], d["ema_d_full"]


def _gather_window_1d(stream: np.ndarray, end_idxs: np.ndarray, win_len: int) -> np.ndarray:
    """Strictly causal left-zero-padded gather of `win_len` bars ending at `end_idxs[k]`."""
    B = len(end_idxs); C = stream.shape[1]
    out = np.zeros((B, win_len, C), dtype=np.float32)
    n_s = len(stream)
    offsets = np.arange(-win_len + 1, 1, dtype=np.int64)
    idx_mat = end_idxs[:, None] + offsets[None, :]
    valid = (end_idxs[:, None] >= 0) & (idx_mat >= 0) & (idx_mat < n_s)
    safe_i = np.clip(idx_mat, 0, max(0, n_s - 1))
    if n_s > 0:
        gathered = stream[safe_i]
        out = np.where(valid[:, :, None], gathered, 0.0).astype(np.float32)
    return out


def run_causality_gate() -> None:
    rng = np.random.default_rng(1111); n = 600
    ts = np.arange(n, dtype=np.int64) * 3600 + 1_700_000_000; c = 100.0 + np.cumsum(rng.normal(0, 0.35, n))
    o = np.concatenate(([c[0]], c[:-1])); h = np.maximum(o, c) + np.abs(rng.normal(0, 0.25, n)); l = np.minimum(o, c) - np.abs(rng.normal(0, 0.25, n))
    v = np.exp(rng.normal(5.0, 0.5, n)); spr = np.full(n, 0.02); cvd = rng.normal(0, 15.0, n)
    # Synthetic M15 (4x H1) and D1 back-data
    m_n = n * 4; mts = np.arange(m_n, dtype=np.int64) * 900 + 1_700_000_000; mc = 100.0 + np.cumsum(rng.normal(0, 0.15, m_n))
    mo = np.concatenate(([mc[0]], mc[:-1])); mh = np.maximum(mo, mc) + 0.1; ml = np.minimum(mo, mc) - 0.1
    m15_1 = {"ts": mts.copy(), "o": mo.copy(), "h": mh.copy(), "l": ml.copy(), "c": mc.copy(), "tick_count": np.full(m_n, 40.0), "median_spread": np.full(m_n, 0.02), "tick_cvd": rng.normal(0, 5.0, m_n)}
    m15_2 = {k: arr.copy() for k, arr in m15_1.items()}
    cut = 340
    m15_cut_mask = (mts // 3600) > (int(ts[cut]) // 3600)
    for fld in ("o", "h", "l", "c"): m15_2[fld][m15_cut_mask] *= 6.0

    d_ts = np.arange(200, dtype=np.int64) * 86_400 + 1_685_000_000; dc = 100.0 + np.cumsum(rng.normal(0, 0.8, 200))
    dr1 = {"EURUSD": {"ts": d_ts.copy(), "o": dc.copy(), "h": dc + 1.0, "l": dc - 1.0, "c": dc.copy()}}
    dr2 = {"EURUSD": {k: arr.copy() for k, arr in dr1["EURUSD"].items()}}
    d_fut = d_ts > int(ts[cut]) - 86_400
    for fld in ("o", "h", "l", "c"): dr2["EURUSD"][fld][d_fut] *= 8.0
    mt1 = {"vix_z": (d_ts.copy(), rng.normal(0.0, 1.0, 200))}; mt2 = {"vix_z": (d_ts.copy(), mt1["vix_z"][1].copy())}
    mt2["vix_z"][1][d_fut] += 99.0

    c2 = c.copy(); h2 = h.copy(); l2 = l.copy(); o2 = o.copy()
    c2[cut + 1 :] *= 5.0; h2[cut + 1 :] *= 5.0; l2[cut + 1 :] *= 5.0; o2[cut + 1 :] *= 5.0
    p1 = {"EURUSD": build_symbol_base_panel("EURUSD", ts, o, h, l, c, v, spr, cvd, m15_1, dr1, mt1), "GBPUSD": build_symbol_base_panel("GBPUSD", ts, o, h, l, c * 1.1, v, spr, cvd, None, {}, mt1)}
    p2 = {"EURUSD": build_symbol_base_panel("EURUSD", ts, o2, h2, l2, c2, v, spr, cvd, m15_2, dr2, mt2), "GBPUSD": build_symbol_base_panel("GBPUSD", ts, o2, h2, l2, c2 * 1.1, v, spr, cvd, None, {}, mt2)}
    enrich_cross_asset_synchronous(p1); enrich_cross_asset_synchronous(p2)

    e1, e2 = p1["EURUSD"], p2["EURUSD"]; rc = cut - e1["start"]
    dx = float(np.max(np.abs(e1["X"][: rc + 1] - e2["X"][: rc + 1])))
    dh1 = float(np.max(np.abs(e1["h1_stream"][: cut + 1] - e2["h1_stream"][: cut + 1])))
    probe_i = np.array([cut], dtype=np.int64)
    dm15 = float(np.max(np.abs(_gather_window_1d(e1["m15_stream"], e1["m15_idx_full"][probe_i], M15_LEN) - _gather_window_1d(e2["m15_stream"], e2["m15_idx_full"][probe_i], M15_LEN))))
    dh4 = float(np.max(np.abs(_gather_window_1d(e1["h4_stream"], e1["h4_idx_full"][probe_i], H4_LEN) - _gather_window_1d(e2["h4_stream"], e2["h4_idx_full"][probe_i], H4_LEN))))
    dd1 = float(np.max(np.abs(_gather_window_1d(e1["d1_stream"], e1["d1_idx_full"][probe_i], D1_LEN) - _gather_window_1d(e2["d1_stream"], e2["d1_idx_full"][probe_i], D1_LEN))))
    assert dx == 0.0 and dh1 == 0.0 and dm15 == 0.0 and dh4 == 0.0 and dd1 == 0.0, f"WAVE 11 CAUSALITY BREACH: {dx},{dm15},{dh1},{dh4},{dd1}"
    print(f"  [WAVE 11 5-STREAM CAUSALITY PASS] X={dx:.2e} M15={dm15:.2e} H1={dh1:.2e} H4={dh4:.2e} D1/BackData={dd1:.2e}", flush=True)


# ------------------------------------------------------------------ 2. ~200M-Total / ~135M-Active Mega-MTF-Falcon-MoE Architecture

class RMSNorm(nn.Module):
    def __init__(self, dim: int, eps: float = 1e-6) -> None:
        super().__init__()
        self.weight = nn.Parameter(torch.ones(dim)); self.eps = eps
    def forward(self, x: torch.Tensor) -> torch.Tensor:
        return x * torch.rsqrt(x.pow(2).mean(dim=-1, keepdim=True) + self.eps) * self.weight


class DropPath(nn.Module):
    def __init__(self, drop_prob: float = 0.0) -> None:
        super().__init__()
        self.drop_prob = drop_prob
    def forward(self, x: torch.Tensor) -> torch.Tensor:
        if self.drop_prob <= 0.0 or not self.training: return x
        keep = 1.0 - self.drop_prob
        mask = x.new_empty((x.shape[0],) + (1,) * (x.ndim - 1)).bernoulli_(keep)
        return x * mask / keep


class SwiGLU(nn.Module):
    def __init__(self, dim: int, hidden_dim: int, dropout: float = 0.0) -> None:
        super().__init__()
        self.w12 = nn.Linear(dim, hidden_dim * 2, bias=False)
        self.w3 = nn.Linear(hidden_dim, dim, bias=False)
        self.drop = nn.Dropout(dropout) if dropout > 0.0 else nn.Identity()
    def forward(self, x: torch.Tensor) -> torch.Tensor:
        a, b = self.w12(x).chunk(2, dim=-1)
        return self.w3(self.drop(F.silu(a) * b))


class HighActiveSparseSwiGLUMoE(nn.Module):
    """High-Active Sparse SwiGLU MoE: 2 Shared Experts + 8 Routed Experts (Top-4 Active = 6/10 experts active/token!).
    100% static tensor shapes -> zero XLA recompilation on Kaggle TPU v5e-8!"""
    def __init__(self, dim: int, hidden_dim: int, n_routed: int = 8, top_k: int = 4, dropout: float = 0.20) -> None:
        super().__init__()
        self.n_routed = n_routed; self.top_k = top_k
        self.router = nn.Linear(dim, n_routed, bias=False)
        self.shared_1 = SwiGLU(dim, hidden_dim, dropout=dropout)
        self.shared_2 = SwiGLU(dim, hidden_dim, dropout=dropout)
        self.experts = nn.ModuleList([SwiGLU(dim, hidden_dim, dropout=dropout) for _ in range(n_routed)])

    def forward(self, x: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
        logits = self.router(x); probs = F.softmax(logits, dim=-1)
        top_v, top_i = torch.topk(probs, k=self.top_k, dim=-1)
        top_v = top_v / (top_v.sum(dim=-1, keepdim=True) + 1e-6)
        weights = torch.zeros_like(probs).scatter_(-1, top_i, top_v)
        exp_stack = torch.stack([e(x) for e in self.experts], dim=-2)
        routed = (exp_stack * weights.unsqueeze(-1)).sum(dim=-2)
        imp = probs.reshape(-1, self.n_routed).mean(dim=0)
        load = (weights > 0).float().reshape(-1, self.n_routed).mean(dim=0)
        lb_loss = self.n_routed * (imp * load).sum()
        return 0.5 * (self.shared_1(x) + self.shared_2(x)) + routed, lb_loss


class GatedCausalHyenaBlock(nn.Module):
    def __init__(self, dim: int, dilation: int, dropout: float = 0.16) -> None:
        super().__init__()
        self.dilation = dilation; self.norm = RMSNorm(dim)
        self.in_proj = nn.Linear(dim, dim * 2, bias=False)
        self.dw_conv = nn.Conv1d(dim, dim, kernel_size=5, dilation=dilation, groups=dim)
        self.out_proj = nn.Linear(dim, dim, bias=False); self.drop = nn.Dropout(dropout)
    def forward(self, x: torch.Tensor) -> torch.Tensor:
        u, g = self.in_proj(self.norm(x)).chunk(2, dim=-1)
        uc = self.dw_conv(F.pad(u.transpose(1, 2), (4 * self.dilation, 0))).transpose(1, 2)
        return x + self.drop(self.out_proj(F.silu(g) * uc))


class Falcon23DualBranchLayer(nn.Module):
    """Exact arXiv:2608.27763 Fast Weight Attention (Falcon-2 per-channel plasticity + Falcon-3 B=4
    bounded rehearsal) over causal prefix-aligned `(phi(k_{t-1}), v_t)` pairs (`x_1 = 0, eta_1 = 0`)."""
    def __init__(self, dim: int, n_heads: int = 6, d_head: int = 32, rehearsal_b: int = 4, dropout: float = 0.16) -> None:
        super().__init__()
        self.n_heads = n_heads; self.d_head = d_head; self.rehearsal_b = rehearsal_b
        inner = n_heads * d_head; self.norm = RMSNorm(dim)
        self.f2_qkv = nn.Linear(dim, inner * 3, bias=False); self.f2_beta = nn.Linear(dim, inner); self.f2_lam = nn.Linear(dim, n_heads)
        self.f3_qkv = nn.Linear(dim, inner * 3, bias=False); self.f3_beta = nn.Linear(dim, n_heads); self.f3_lam = nn.Linear(dim, n_heads)
        with torch.no_grad():
            self.f2_beta.bias.copy_(torch.linspace(-1.8, 0.9, d_head).repeat(n_heads))
            self.f2_lam.bias.fill_(-2.0); self.f3_beta.bias.fill_(-0.3); self.f3_lam.bias.fill_(-2.0)
        self.out_proj = nn.Linear(inner * 2, dim, bias=False); self.drop = nn.Dropout(dropout)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        B, T, D = x.shape; H = self.n_heads; dh = self.d_head; xn = self.norm(x)
        # Falcon-2 (per-channel plasticity)
        q2, k2, v2 = self.f2_qkv(xn).view(B, T, 3, H, dh).unbind(dim=2)
        phi_q2 = torch.tanh(q2); x2 = torch.zeros_like(k2); x2[:, 1:] = torch.tanh(k2[:, :-1])
        beta2 = 1.92 * torch.sigmoid(self.f2_beta(xn)).view(B, T, H, dh)
        lam2 = 0.02 + 0.35 * torch.sigmoid(self.f2_lam(xn)).view(B, T, H, 1)
        eta2 = beta2 / (x2.pow(2).sum(dim=-1, keepdim=True) + lam2 + 1e-5)
        dec2 = 1.0 - lam2 * eta2
        S2 = x.new_zeros(B, H, dh, dh); o2_l = [x.new_zeros(B, H, dh)]
        for t in range(1, T):
            xt = x2[:, t]; pred = torch.einsum("bhkd,bhk->bhd", S2, xt)
            S2 = S2 * dec2[:, t].unsqueeze(-2) + xt.unsqueeze(-1) * (eta2[:, t] * (v2[:, t] - pred)).unsqueeze(-2)
            o2_l.append(torch.einsum("bhkd,bhk->bhd", S2, phi_q2[:, t]))
        o2 = torch.stack(o2_l, dim=1).reshape(B, T, H * dh)

        # Falcon-3 (B=4 bounded sliding-window rehearsal)
        q3, k3, v3 = self.f3_qkv(xn).view(B, T, 3, H, dh).unbind(dim=2)
        phi_q3 = torch.tanh(q3); x3 = torch.zeros_like(k3); x3[:, 1:] = torch.tanh(k3[:, :-1])
        beta3 = 1.92 * torch.sigmoid(self.f3_beta(xn)).view(B, T, H, 1)
        lam3 = 0.02 + 0.35 * torch.sigmoid(self.f3_lam(xn)).view(B, T, H, 1)
        x3_sq = x3.pow(2).sum(dim=-1, keepdim=True)
        S3 = x.new_zeros(B, H, dh, dh); o3_l = [x.new_zeros(B, H, dh)]; win = self.rehearsal_b
        for t in range(1, T):
            s0 = max(1, t - win + 1); xw = x3[:, s0 : t + 1]; yw = v3[:, s0 : t + 1]; bt = float(t - s0 + 1)
            eta3 = beta3[:, t] / (x3_sq[:, s0 : t + 1].mean(dim=1) + lam3[:, t] + 1e-5)
            pred_w = torch.einsum("bhkd,bwhk->bwhd", S3, xw)
            grad = torch.einsum("bwhk,bwhd->bhkd", xw, yw - pred_w) / bt
            S3 = (1.0 - eta3 * lam3[:, t]).unsqueeze(-1) * S3 + eta3.unsqueeze(-1) * grad
            o3_l.append(torch.einsum("bhkd,bhk->bhd", S3, phi_q3[:, t]))
        o3 = torch.stack(o3_l, dim=1).reshape(B, T, H * dh)
        return x + self.drop(self.out_proj(torch.cat([o2, o3], dim=-1)))


class CausalTransformerBlock(nn.Module):
    def __init__(self, dim: int, n_heads: int = 8, dropout: float = 0.16, drop_path: float = 0.08) -> None:
        super().__init__()
        self.n_heads = n_heads; self.dh = dim // n_heads
        self.n1 = RMSNorm(dim); self.qkv = nn.Linear(dim, dim * 3, bias=False); self.o = nn.Linear(dim, dim, bias=False)
        self.n2 = RMSNorm(dim); self.ff = SwiGLU(dim, int(dim * 2), dropout=dropout)
        self.drop = nn.Dropout(dropout); self.dp = DropPath(drop_path)
    def forward(self, x: torch.Tensor) -> torch.Tensor:
        B, T, D = x.shape
        q, k, v = self.qkv(self.n1(x)).view(B, T, 3, self.n_heads, self.dh).unbind(dim=2)
        attn = F.scaled_dot_product_attention(q.transpose(1, 2), k.transpose(1, 2), v.transpose(1, 2), is_causal=True)
        x = x + self.dp(self.drop(self.o(attn.transpose(1, 2).contiguous().view(B, T, D))))
        return x + self.dp(self.drop(self.ff(self.n2(x))))


class MegaMoEBlock(nn.Module):
    def __init__(self, dim: int = 1024, n_heads: int = 16, n_routed: int = 8, top_k: int = 4, moe_hidden: int = 768, dropout: float = 0.22, drop_path: float = 0.12) -> None:
        super().__init__()
        self.n_heads = n_heads; self.dh = dim // n_heads
        self.n1 = RMSNorm(dim); self.qkv = nn.Linear(dim, dim * 3, bias=False); self.o = nn.Linear(dim, dim, bias=False)
        self.n2 = RMSNorm(dim); self.moe = HighActiveSparseSwiGLUMoE(dim, moe_hidden, n_routed=n_routed, top_k=top_k, dropout=dropout)
        self.drop = nn.Dropout(dropout); self.dp = DropPath(drop_path)
    def forward(self, x: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
        B, T, D = x.shape
        q, k, v = self.qkv(self.n1(x)).view(B, T, 3, self.n_heads, self.dh).unbind(dim=2)
        attn = F.scaled_dot_product_attention(q.transpose(1, 2), k.transpose(1, 2), v.transpose(1, 2))
        x = x + self.dp(self.drop(self.o(attn.transpose(1, 2).contiguous().view(B, T, D))))
        m_out, lb = self.moe(self.n2(x))
        return x + self.dp(self.drop(m_out)), lb


class NexusV12MegaMtfFalconMoE(nn.Module):
    """~200M-Total / ~135M-Active Kaggle Flagship Multi-Timeframe Architecture:
    - 4 Native Timeframe Encoders:
        * M15 (64x8):  Hyena(1,2,4,8) + Falcon-2/3 Fast Weight Attention @ d=512
        * H1  (96x12): Hyena(1,2,4,8,16,32) + Falcon-2/3 Fast Weight Attention @ d=768
        * H4  (64x8):  2-Layer Causal Transformer @ d=512
        * D1/W1+BackData (64x10): 2-Layer Causal Transformer @ d=512
    - Hierarchical Cross-Timeframe Token Fusion (9 Semantic Feature Tokens + 4x4 Multi-Scale MTF Tokens = 26 Tokens @ d=1024)
    - 5-Layer d=1024 High-Active Sparse SwiGLU MoE Transformer (16 heads, 2 shared + 8 routed, top-4 active!)
    - Deep Wide SwiGLU-Dory K=6 Loop (`d=1024`, hidden=2048) + Multi-Horizon/Clean-Path/QR-DQN Heads!
    """
    def __init__(self, d_m15: int = 512, d_h1: int = 768, d_htf: int = 512, d_model: int = 1024, n_moe_layers: int = 5, n_loops: int = 6, dropout: float = 0.22, use_ckpt: bool = True) -> None:
        super().__init__()
        self.d_model = d_model; self.n_loops = n_loops; self.use_ckpt = use_ckpt

        # 1. Native M15 Execution Stream (64 bars = 16h)
        self.m15_in = nn.Linear(M15_CH, d_m15)
        self.m15_hyena = nn.ModuleList([GatedCausalHyenaBlock(d_m15, dil, dropout=0.16) for dil in (1, 2, 4, 8)])
        self.m15_falcon = Falcon23DualBranchLayer(d_m15, n_heads=4, d_head=32, rehearsal_b=4, dropout=0.16)
        self.m15_norm = RMSNorm(d_m15); self.m15_to_d = nn.Linear(d_m15, d_model, bias=False)

        # 2. Native H1 Intraday Stream (96 bars = 4 days)
        self.h1_in = nn.Linear(H1_CH, d_h1)
        self.h1_hyena = nn.ModuleList([GatedCausalHyenaBlock(d_h1, dil, dropout=0.16) for dil in (1, 2, 4, 8, 16, 32)])
        self.h1_falcon = Falcon23DualBranchLayer(d_h1, n_heads=6, d_head=32, rehearsal_b=4, dropout=0.16)
        self.h1_norm = RMSNorm(d_h1); self.h1_to_d = nn.Linear(d_h1, d_model, bias=False)

        # 3. Native H4 Swing Stream (64 bars = 10.6 days)
        self.h4_in = nn.Linear(H4_CH, d_htf)
        self.h4_pos = nn.Parameter(torch.randn(1, H4_LEN, d_htf) * 0.02)
        self.h4_tr = nn.ModuleList([CausalTransformerBlock(d_htf, n_heads=8, dropout=0.16, drop_path=0.06) for _ in range(2)])
        self.h4_norm = RMSNorm(d_htf); self.h4_to_d = nn.Linear(d_htf, d_model, bias=False)

        # 4. Native D1/W1 + Deep 30-Year Back-Data Stream (64 days = 3 months + 200d/52w regime!)
        self.d1_in = nn.Linear(D1_CH, d_htf)
        self.d1_pos = nn.Parameter(torch.randn(1, D1_LEN, d_htf) * 0.02)
        self.d1_tr = nn.ModuleList([CausalTransformerBlock(d_htf, n_heads=8, dropout=0.16, drop_path=0.06) for _ in range(2)])
        self.d1_norm = RMSNorm(d_htf); self.d1_to_d = nn.Linear(d_htf, d_model, bias=False)

        # 5. Semantic 9-Group Feature Tokenizers + Unified 26-Token Cross-Timeframe MoE Transformer @ d=1024
        self.g_freqs = nn.ParameterList([nn.Parameter(torch.randn(b - a, 6) * 0.35) for a, b in FEAT_GROUPS])
        self.g_projs = nn.ModuleList([nn.Linear((b - a) * 13, d_model) for a, b in FEAT_GROUPS])
        self.cls_tok = nn.Parameter(torch.randn(1, 1, d_model) * 0.02)
        # Tokens: 1 CLS + 9 semantic feature groups + 4 M15 + 4 H1 + 4 H4 + 4 D1 = 26 tokens!
        self.tok_pos = nn.Parameter(torch.randn(1, 26, d_model) * 0.02)
        self.moe_blocks = nn.ModuleList([
            MegaMoEBlock(d_model, n_heads=16, n_routed=8, top_k=4, moe_hidden=768, dropout=dropout, drop_path=0.05 + 0.02 * i)
            for i in range(n_moe_layers)
        ])
        self.moe_norm = RMSNorm(d_model)

        # 6. Deep Wide SwiGLU-Dory K=6 Loop @ d=1024
        self.drop = nn.Dropout(dropout)
        self.loop_norm = RMSNorm(d_model)
        self.loop_swiglu = SwiGLU(d_model * 2, d_model * 2, dropout=dropout)
        self.loop_proj = nn.Linear(d_model * 2, d_model, bias=False)
        self.loop_gate = nn.Linear(d_model * 2, d_model)

        # 7. Multi-Horizon + Distributional + Clean-Path Heads
        self.head_cls = nn.Linear(d_model, 3)
        self.head_quant = nn.Linear(d_model, 2 * N_QUANTILES)
        self.head_mfe_mae = nn.Linear(d_model, 4)
        self.head_r12 = nn.Linear(d_model, 2)
        self.head_clean = nn.Linear(d_model, 2)

        self.register_buffer("sign_mask", torch.from_numpy(SIGN_MASK_72))
        self.register_buffer("m15_sign", torch.from_numpy(M15_SIGN_8))
        self.register_buffer("h1_sign", torch.from_numpy(H1_SIGN_12))
        self.register_buffer("h4_sign", torch.from_numpy(H4_SIGN_8))
        self.register_buffer("d1_sign", torch.from_numpy(D1_SIGN_10))

    def param_summary(self) -> tuple[int, int]:
        total = sum(p.numel() for p in self.parameters())
        # Inactive params are the (n_routed - top_k) = 4 inactive routed experts per MoE layer
        inactive = sum(sum(p.numel() for p in blk.moe.experts[4:].parameters()) for blk in self.moe_blocks)
        return total, total - inactive

    def _encode_streams(self, s_m15, s_h1, s_h4, s_d1):
        hm = F.silu(self.m15_in(s_m15))
        for hl in self.m15_hyena: hm = hl(hm)
        hm = self.m15_norm(self.m15_falcon(hm))
        m15_tok = self.m15_to_d(hm[:, 15::16, :])   # 4 strictly-causal summary tokens (last bar of each 4h chunk)

        hh = F.silu(self.h1_in(s_h1))
        for hl in self.h1_hyena: hh = hl(hh)
        hh = self.h1_norm(self.h1_falcon(hh))
        h1_tok = self.h1_to_d(hh[:, 23::24, :])     # 4 strictly-causal daily summary tokens across 96h

        h4 = F.silu(self.h4_in(s_h4)) + self.h4_pos
        for blk in self.h4_tr: h4 = blk(h4)
        h4_tok = self.h4_to_d(self.h4_norm(h4)[:, 15::16, :])  # 4 causal swing tokens

        hd = F.silu(self.d1_in(s_d1)) + self.d1_pos
        for blk in self.d1_tr: hd = blk(hd)
        d1_tok = self.d1_to_d(self.d1_norm(hd)[:, 15::16, :])  # 4 causal 3-month back-data tokens
        return m15_tok, h1_tok, h4_tok, d1_tok

    def forward_single(self, x: torch.Tensor, s_m15: torch.Tensor, s_h1: torch.Tensor, s_h4: torch.Tensor, s_d1: torch.Tensor):
        B = x.shape[0]
        if self.use_ckpt and self.training and (not USE_XLA):
            m15_tok, h1_tok, h4_tok, d1_tok = grad_checkpoint(self._encode_streams, s_m15, s_h1, s_h4, s_d1, use_reentrant=False)
        else:
            m15_tok, h1_tok, h4_tok, d1_tok = self._encode_streams(s_m15, s_h1, s_h4, s_d1)

        toks = [self.cls_tok.expand(B, -1, -1)]
        for (a, b), freq, proj in zip(FEAT_GROUPS, self.g_freqs, self.g_projs):
            xg = x[:, a:b]; ang = 2.0 * math.pi * xg.unsqueeze(-1) * freq.unsqueeze(0)
            toks.append(F.silu(proj(torch.cat([xg, torch.sin(ang).flatten(1), torch.cos(ang).flatten(1)], dim=1))).unsqueeze(1))
        toks.extend([m15_tok, h1_tok, h4_tok, d1_tok])
        z = torch.cat(toks, dim=1) + self.tok_pos   # (B, 26, 1024)

        lb_total = x.new_zeros(())
        for blk in self.moe_blocks:
            if self.use_ckpt and self.training and (not USE_XLA):
                z, lb = grad_checkpoint(blk, z, use_reentrant=False)
            else:
                z, lb = blk(z)
            lb_total = lb_total + lb
        h0 = self.moe_norm(z)[:, 0, :]

        h = h0; l_mid = q_mid = None
        for step in range(self.n_loops):
            inp = torch.cat([self.loop_norm(h), h0], dim=1)
            h = h + self.drop(torch.sigmoid(self.loop_gate(inp)) * self.loop_proj(self.loop_swiglu(inp)))
            if step == 2:
                hm = self.loop_norm(h); l_mid = self.head_cls(hm); q_mid = self.head_quant(hm).view(B, 2, N_QUANTILES)
        hf = self.loop_norm(h)
        return (
            self.head_cls(hf), self.head_quant(hf).view(B, 2, N_QUANTILES), F.softplus(self.head_mfe_mae(hf)),
            self.head_r12(hf), self.head_clean(hf), l_mid, q_mid, lb_total / len(self.moe_blocks),
        )

    def forward(self, x, s_m15, s_h1, s_h4, s_d1):
        lf_p, qf_p, mm_p, r12_p, cln_p, lm_p, qm_p, lb_p = self.forward_single(x, s_m15, s_h1, s_h4, s_d1)
        lf_n, qf_n, mm_n, r12_n, cln_n, lm_n, qm_n, lb_n = self.forward_single(
            x * self.sign_mask, s_m15 * self.m15_sign, s_h1 * self.h1_sign, s_h4 * self.h4_sign, s_d1 * self.d1_sign
        )
        return (
            0.5 * (lf_p + lf_n[:, [1, 0, 2]]), 0.5 * (qf_p + qf_n[:, [1, 0], :]),
            0.5 * (mm_p + mm_n[:, [2, 3, 0, 1]]), 0.5 * (r12_p + r12_n[:, [1, 0]]),
            0.5 * (cln_p + cln_n[:, [1, 0]]), 0.5 * (lm_p + lm_n[:, [1, 0, 2]]),
            0.5 * (qm_p + qm_n[:, [1, 0], :]), 0.5 * (lb_p + lb_n),
        )


class NexusV11EdgeXLStudent(nn.Module):
    """Exact bit-for-bit twin of `crates/talyon-ai/src/nexus_v11.rs::NexusV11EdgeProModel` (`2.47M` params)."""
    def __init__(self, feat_dim: int = FEAT_DIM, n_freq: int = 8, d_model: int = 512, n_loops: int = 6) -> None:
        super().__init__()
        self.feat_dim = feat_dim; self.n_freq = n_freq; self.d_model = d_model; self.n_loops = n_loops
        self.plr_freq = nn.Parameter(torch.randn(feat_dim, n_freq) * 0.35)
        self.plr_proj = nn.Linear(feat_dim * (2 * n_freq + 1), d_model)
        self.loop_norm_w = nn.Parameter(torch.ones(d_model))
        self.loop_fc1_a = nn.Linear(d_model * 2, d_model); self.loop_fc1_b = nn.Linear(d_model * 2, d_model)
        self.loop_fc2 = nn.Linear(d_model, d_model); self.loop_gate = nn.Linear(d_model * 2, d_model)
        self.head_cls = nn.Linear(d_model, 3); self.head_q = nn.Linear(d_model, 2)
        self.head_cvar = nn.Linear(d_model, 2); self.head_mfe = nn.Linear(d_model, 2)
        self.skip_cls = nn.Linear(feat_dim, 3); self.skip_q = nn.Linear(feat_dim, 2)
        self.register_buffer("sign_mask", torch.from_numpy(SIGN_MASK_72))

    def _one(self, x: torch.Tensor):
        ang = 2.0 * math.pi * x.unsqueeze(-1) * self.plr_freq.unsqueeze(0)
        pf = torch.cat([x, torch.sin(ang).flatten(1), torch.cos(ang).flatten(1)], dim=1)
        h0 = F.silu(self.plr_proj(pf)); h = h0
        for _ in range(self.n_loops):
            hn = h * torch.rsqrt(h.pow(2).mean(dim=-1, keepdim=True) + 1e-6) * self.loop_norm_w
            inp = torch.cat([hn, h0], dim=1)
            h = h + torch.sigmoid(self.loop_gate(inp)) * self.loop_fc2(F.silu(self.loop_fc1_a(inp)) * self.loop_fc1_b(inp))
        hf = h * torch.rsqrt(h.pow(2).mean(dim=-1, keepdim=True) + 1e-6) * self.loop_norm_w
        return self.head_cls(hf) + self.skip_cls(x), self.head_q(hf) + self.skip_q(x), self.head_cvar(hf), F.softplus(self.head_mfe(hf))

    def forward(self, x: torch.Tensor):
        lp, qp, cp, mp = self._one(x); ln, qn, cn, mn = self._one(x * self.sign_mask)
        return 0.5 * (lp + ln[:, [1, 0, 2]]), 0.5 * (qp + qn[:, [1, 0]]), 0.5 * (cp + cn[:, [1, 0]]), 0.5 * (mp + mn[:, [1, 0]])


def pinball_quantile_loss(pred_q: torch.Tensor, target: torch.Tensor, sample_w: torch.Tensor) -> torch.Tensor:
    taus = pred_q.new_tensor(QUANTILE_TAUS).view(1, 1, N_QUANTILES)
    diff = target.unsqueeze(-1) - pred_q
    return (torch.maximum(taus * diff, (taus - 1.0) * diff).mean(dim=(1, 2)) * sample_w).mean()


# ------------------------------------------------------------------ 3. Causal RankGate, Learner-1 v2, ExitCritic v3, Exporters

class CausalRollingRankGate:
    def __init__(self, window: int = 1200) -> None:
        self.window = window; self.buf: collections.deque[float] = collections.deque(); self.sorted_buf: list[float] = []
    def push_and_quantile(self, val: float) -> float:
        n = len(self.sorted_buf)
        if n < 80:
            self.buf.append(val); bisect.insort(self.sorted_buf, val); return 0.5
        q = bisect.bisect_right(self.sorted_buf, val) / n
        if n >= self.window:
            old = self.buf.popleft(); del self.sorted_buf[bisect.bisect_left(self.sorted_buf, old)]
        self.buf.append(val); bisect.insort(self.sorted_buf, val); return q


@dataclasses.dataclass
class LearnerEpisode:
    symbol: str; session_bucket: int; vol_bucket: int; side: int
    realized_r: float; slippage_r: float; exit_ts: int; fingerprint: np.ndarray


@dataclasses.dataclass
class RegimeNode:
    symbol: str; session_bucket: int; vol_bucket: int; centroid: np.ndarray
    long_mean_r: float = 0.0; short_mean_r: float = 0.0; long_weight: float = 0.0; short_weight: float = 0.0
    mean_slippage_r: float = 0.0; contradiction_score: float = 0.0; last_updated_ts: int = 0; total_episodes: int = 0


class LearnerMemoryGraphV2:
    def __init__(self) -> None:
        self.half_life_sec = 45.0 * 86_400.0; self.max_episodes = 8_000; self.max_nodes = 192
        self.min_eff_weight = 4.0; self.ema_alpha = 0.14; self.contradiction_fast_alpha = 0.35
        self.episodes: list[LearnerEpisode] = []; self.nodes: dict[tuple[str, int, int], RegimeNode] = {}
        self.settled_eq: float = 0.0; self.settled_peak: float = 0.0
    def ingest_settled_trade(self, ep: LearnerEpisode, now_ts: int) -> bool:
        if ep.exit_ts > now_ts: return False
        self.episodes.append(ep); self.settled_eq += ep.realized_r
        if self.settled_eq > self.settled_peak: self.settled_peak = self.settled_eq
        if len(self.episodes) > self.max_episodes: self.episodes = self.episodes[-self.max_episodes :]
        return True
    def causal_rank_boost(self) -> float:
        dd = max(0.0, self.settled_peak - self.settled_eq)
        return 0.035 if dd >= 35.0 else (0.020 if dd >= 20.0 else 0.0)
    def dream(self, now_ts: int) -> None:
        if not self.episodes: return
        ln2 = math.log(2.0); new_nodes: dict[tuple[str, int, int], RegimeNode] = {}
        for ep in self.episodes:
            if ep.exit_ts > now_ts: continue
            ep_w = math.exp(-ln2 * max(0.0, float(now_ts - ep.exit_ts)) / self.half_life_sec)
            if ep_w < 0.05: continue
            key = (ep.symbol, ep.session_bucket, ep.vol_bucket)
            if key in new_nodes:
                n = new_nodes[key]; a = self.ema_alpha
                pm = n.long_mean_r if ep.side > 0 else n.short_mean_r; pw = n.long_weight if ep.side > 0 else n.short_weight
                if pw >= 2.0 and abs(pm) >= 0.08 and (pm * ep.realized_r) < -0.02:
                    a = self.contradiction_fast_alpha; n.contradiction_score = min(10.0, n.contradiction_score + 1.0)
                    if ep.side > 0: n.long_weight *= 0.65
                    else: n.short_weight *= 0.65
                else: n.contradiction_score *= 0.90
                if ep.side > 0:
                    nw = n.long_weight + ep_w; ea = max(a, ep_w / max(nw, 1e-6)); n.long_mean_r = (1.0 - ea) * n.long_mean_r + ea * ep.realized_r; n.long_weight = nw
                else:
                    nw = n.short_weight + ep_w; ea = max(a, ep_w / max(nw, 1e-6)); n.short_mean_r = (1.0 - ea) * n.short_mean_r + ea * ep.realized_r; n.short_weight = nw
                old_t = max(1e-6, n.long_weight + n.short_weight - ep_w); nt = old_t + ep_w
                n.mean_slippage_r = (n.mean_slippage_r * old_t + ep.slippage_r * ep_w) / nt
                mix = float(np.clip(ep_w / nt, 0.02, 0.5)); n.centroid = (n.centroid * (1.0 - mix) + ep.fingerprint * mix).astype(np.float32)
                n.last_updated_ts = max(now_ts, n.last_updated_ts); n.total_episodes += 1
            else:
                new_nodes[key] = RegimeNode(ep.symbol, ep.session_bucket, ep.vol_bucket, ep.fingerprint.copy(), ep.realized_r if ep.side > 0 else 0.0, ep.realized_r if ep.side < 0 else 0.0, ep_w if ep.side > 0 else 0.0, ep_w if ep.side < 0 else 0.0, ep.slippage_r, 0.0, now_ts, 1)
        pruned = {k: v for k, v in new_nodes.items() if (v.long_weight + v.short_weight) >= 0.30}
        if len(pruned) > self.max_nodes:
            pruned = dict(sorted(pruned.items(), key=lambda kv: kv[1].long_weight + kv[1].short_weight, reverse=True)[: self.max_nodes])
        self.nodes = pruned
    def retrieve_context(self, symbol: str, sess: int, vol_b: int, fp: np.ndarray, now_ts: int):
        if not self.nodes: return 0.0, 0.0, 0.0, 0.0, False
        ln2 = math.log(2.0); fp_n = float(np.linalg.norm(fp)) + 1e-6
        lw_s = sw_s = lm_s = sm_s = sl_s = tw_s = cs_s = 0.0
        for n in self.nodes.values():
            if n.symbol != symbol: continue
            rec = math.exp(-ln2 * max(0.0, float(now_ts - n.last_updated_ts)) / self.half_life_sec)
            sm = 1.0 if n.session_bucket == sess else 0.35; vm = 1.0 if n.vol_bucket == vol_b else (0.55 if abs(n.vol_bucket - vol_b) == 1 else 0.25)
            rel = rec * sm * vm * (0.45 + 0.55 * max(0.0, float(np.dot(fp, n.centroid)) / (fp_n * (float(np.linalg.norm(n.centroid)) + 1e-6))))
            if rel < 0.05: continue
            if n.long_weight > 0.0: w = rel * n.long_weight; lw_s += w; lm_s += w * n.long_mean_r
            if n.short_weight > 0.0: w = rel * n.short_weight; sw_s += w; sm_s += w * n.short_mean_r
            wt = rel * (n.long_weight + n.short_weight); tw_s += wt; sl_s += wt * n.mean_slippage_r; cs_s += wt * n.contradiction_score
        if tw_s <= 1e-6: return 0.0, 0.0, 0.0, 0.0, False
        le = float(np.clip(lm_s / lw_s, -1.5, 1.5)) if lw_s >= self.min_eff_weight else 0.0
        se = float(np.clip(sm_s / sw_s, -1.5, 1.5)) if sw_s >= self.min_eff_weight else 0.0
        return le, se, float(np.clip(sl_s / tw_s, 0.0, 1.0)), float(np.clip(tw_s / (tw_s + self.min_eff_weight), 0.0, 1.0)), (cs_s / tw_s) >= 2.2


def dory_learner_veto_adjust(qb: float, qs: float, mem) -> tuple[float, float]:
    le, se, slp, trust, shift = mem
    if trust <= 1e-4 and not shift: return qb, qs
    pen_l = 0.25 * trust * min(0.0, le); pen_s = 0.25 * trust * min(0.0, se)
    slp_pen = 0.35 * trust * max(0.0, slp - 0.14); sh_pen = 0.08 if shift else 0.0
    return qb + pen_l - slp_pen - sh_pen, qs + pen_s - slp_pen - sh_pen


@dataclasses.dataclass
class ExitPolicyCfg:
    min_bars_before_exit: int = 3; flip_prob: float = 0.56; flip_gap: float = 0.18
    cut_val_thresh: float = -0.22; profit_val_thresh: float = -0.30; min_lock_r: float = 1.35
    be_trigger_r: float = 1.15; partial_trigger_r: float = 0.0; partial_close_frac: float = 0.0
    trail_start_r: float = 1.65; trail_dist_r: float = 0.75
    runner_trigger_r: float = 1.70; runner_prob: float = 0.38; runner_tp_r: float = 3.50


def build_rust_exit_state_12(p_our, p_opp, p_w, entry_p, pred_vol, unr_r, peak_r, step_k, spr_over_risk) -> np.ndarray:
    """Bit-exact 12-feature state vector matching `crates/talyon-ai/src/nexus_exit.rs::ContinuationValueNet`."""
    return np.array([
        p_our, p_opp, p_w, p_our - entry_p, pred_vol,
        float(np.clip(unr_r, -2.0, 6.0)), float(np.clip(peak_r, 0.0, 6.0)),
        float(np.clip(peak_r - unr_r, 0.0, 6.0)),
        float(np.clip(step_k / float(HORIZON_BARS), 0.0, 2.0)),
        float(np.clip(spr_over_risk, 0.0, 1.0)),
        0.0, 0.0,
    ], dtype=np.float64)


def train_exit_critic_v3(panels, probs_by_sym, ts_train_end: int, seed: int) -> dict[str, Any]:
    """Train exact 12->32->1 Squared-ReLU ContinuationValueNet matching Rust `nexus_exit.rs` bit-for-bit."""
    rng = np.random.default_rng(seed); xs, ys = [], []
    for sym, d in panels.items():
        if sym not in probs_by_sym: continue
        probs = probs_by_sym[sym]; elig = np.flatnonzero(d["ts_exit"] < ts_train_end)
        if len(elig) < 100: continue
        pick = rng.choice(elig, size=min(len(elig), 7_500), replace=False)
        o, h, l, c, spr, atr14 = d["o_full"], d["h_full"], d["l_full"], d["c_full"], d["spr_full"], d["atr14_full"]
        st0 = d["start"]; n_rel = len(probs)
        for k in pick:
            ki = int(k); i = st0 + ki; risk = max(SL_MULT * float(atr14[i]), 1e-9)
            ent = float(o[i + 1]); sp_ent = float(spr[i + 1])
            side = 1 if probs[ki, 0] >= probs[ki, 1] else -1; is_long = side > 0
            entry_p = float(probs[ki, 0] if is_long else probs[ki, 1])
            r_end_2x = float(d["lr2"][ki] if is_long else d["sr2"][ki])
            for step_k in (int(rng.integers(2, 8)), int(rng.integers(8, min(18, HORIZON_BARS)))):
                j = i + step_k
                if is_long:
                    if float(np.min(l[i + 1 : j + 1])) <= ent - risk or float(np.max(h[i + 1 : j + 1])) >= ent + (TP_MULT / SL_MULT) * risk: continue
                    unr_r = (float(c[j]) - ent - float(spr[j])) / risk
                    peak_r = max(unr_r, (float(np.max(h[i + 1 : j + 1])) - ent) / risk)
                    ex_now_2x = ((float(o[j + 1]) - ent) - (sp_ent + float(spr[j + 1]))) / risk
                else:
                    if float(np.max(h[i + 1 : j + 1])) >= ent + risk or float(np.min(l[i + 1 : j + 1])) <= ent - (TP_MULT / SL_MULT) * risk: continue
                    unr_r = (ent - float(c[j]) - float(spr[j])) / risk
                    peak_r = max(unr_r, (ent - float(np.min(l[i + 1 : j + 1]))) / risk)
                    ex_now_2x = ((ent - float(o[j + 1])) - (sp_ent + float(spr[j + 1]))) / risk
                rj = j - st0
                if not (0 <= rj < n_rel): continue
                pb, ps, pw = float(probs[rj, 0]), float(probs[rj, 1]), float(probs[rj, 2])
                p_our, p_opp = (pb, ps) if is_long else (ps, pb)
                pred_vol = float(np.clip(math.exp(float(d["X_full"][j, 13])), 0.1, 6.0))
                xs.append(build_rust_exit_state_12(p_our, p_opp, pw, entry_p, pred_vol, unr_r, peak_r, step_k, float(spr[j]) / risk))
                ys.append(float(np.clip(r_end_2x - ex_now_2x, -2.5, 2.5)))
    if len(xs) < 200:
        return {"hidden_dim": 32, "mean": np.zeros(EXIT_FEAT_DIM), "std": np.ones(EXIT_FEAT_DIM), "w1": np.zeros((32, EXIT_FEAT_DIM)), "b1": np.zeros(32), "w2": np.zeros(32), "b2": 0.0, "w_skip": np.zeros(EXIT_FEAT_DIM)}
    Xa = np.vstack(xs); ya = np.array(ys, dtype=np.float32); mu = Xa.mean(axis=0); sd = np.maximum(Xa.std(axis=0), 1e-3)
    Xn = np.clip((Xa - mu) / sd, -6.0, 6.0).astype(np.float32)
    torch.manual_seed(seed); hdim = 32
    w1 = nn.Parameter(torch.randn(hdim, EXIT_FEAT_DIM) * 0.15); b1 = nn.Parameter(torch.zeros(hdim))
    w2 = nn.Parameter(torch.randn(hdim) * 0.05); b2 = nn.Parameter(torch.zeros(())); ws = nn.Parameter(torch.zeros(EXIT_FEAT_DIM))
    opt = torch.optim.AdamW([w1, b1, w2, b2, ws], lr=2.5e-3, weight_decay=3e-3)
    Xt = torch.from_numpy(Xn); yt = torch.from_numpy(ya)
    for _ in range(14):
        perm = torch.randperm(len(Xt))
        for i in range(0, len(Xt), 2048):
            idx = perm[i : i + 2048]; xb = Xt[idx]; yb = yt[idx]
            h = F.relu(xb @ w1.t() + b1); pred = (h * h) @ w2 + b2 + xb @ ws
            w_asym = 1.0 + 0.25 * ((pred > yb) & (yb < 0.0)).float()
            loss = (F.smooth_l1_loss(pred, yb, beta=0.35, reduction="none") * w_asym).mean()
            opt.zero_grad(); loss.backward(); opt.step()
    return {"hidden_dim": hdim, "mean": mu, "std": sd, "w1": w1.detach().numpy().astype(np.float64), "b1": b1.detach().numpy().astype(np.float64), "w2": w2.detach().numpy().astype(np.float64), "b2": float(b2.detach().item()), "w_skip": ws.detach().numpy().astype(np.float64)}


def predict_exit_net_np(net_dict, state12: np.ndarray) -> float:
    x = np.clip((state12 - net_dict["mean"]) / np.maximum(net_dict["std"], 1e-3), -6.0, 6.0)
    h = np.maximum(net_dict["w1"] @ x + net_dict["b1"], 0.0)
    return float(np.clip(float(net_dict["w2"] @ (h * h) + net_dict["b2"] + net_dict["w_skip"] @ x), -3.0, 3.0))


def simulate_trade_dynamic(d, bar_idx_rel: int, side: int, probs_all, exit_net, cfg: ExitPolicyCfg | None):
    i = d["start"] + bar_idx_rel
    o, h, l, c, spr, atr14, ts_f = d["o_full"], d["h_full"], d["l_full"], d["c_full"], d["spr_full"], d["atr14_full"], d["ts_full"]
    risk = max(SL_MULT * float(atr14[i]), 1e-9); ent = float(o[i + 1]); sp_ent = float(spr[i + 1])
    if cfg is None:
        return float(d["lr1"][bar_idx_rel] if side > 0 else d["sr1"][bar_idx_rel]), float(d["lr2"][bar_idx_rel] if side > 0 else d["sr2"][bar_idx_rel]), int(d["ts_exit"][bar_idx_rel])
    is_long = side > 0
    cur_sl = ent - risk if is_long else ent + risk; cur_tp = ent + (TP_MULT / SL_MULT) * risk if is_long else ent - (TP_MULT / SL_MULT) * risk
    rem_frac = 1.0; realized_gross = 0.0; realized_cost1 = 0.0; partial_taken = False; peak_r = 0.0
    entry_prob = float(probs_all[bar_idx_rel, 0] if is_long else probs_all[bar_idx_rel, 1]); n_rel = len(probs_all); last_j = i + HORIZON_BARS
    for step_k, j in enumerate(range(i + 1, i + HORIZON_BARS + 1), start=1):
        if is_long:
            if step_k >= 2 and float(o[j]) <= cur_sl: realized_gross += rem_frac * (float(o[j]) - ent) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk; return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if float(l[j]) <= cur_sl: realized_gross += rem_frac * (cur_sl - ent) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk; return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if step_k >= 2 and float(o[j]) >= cur_tp: realized_gross += rem_frac * (float(o[j]) - ent) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk; return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if float(h[j]) >= cur_tp: realized_gross += rem_frac * (cur_tp - ent) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk; return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
        else:
            if step_k >= 2 and float(o[j]) >= cur_sl: realized_gross += rem_frac * (ent - float(o[j])) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk; return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if float(h[j]) >= cur_sl: realized_gross += rem_frac * (ent - cur_sl) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk; return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if step_k >= 2 and float(o[j]) <= cur_tp: realized_gross += rem_frac * (ent - float(o[j])) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk; return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if float(l[j]) <= cur_tp: realized_gross += rem_frac * (ent - cur_tp) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk; return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
        if j >= last_j: break
        rel_j = j - d["start"]
        if 0 <= rel_j < n_rel:
            pb, ps, pw = float(probs_all[rel_j, 0]), float(probs_all[rel_j, 1]), float(probs_all[rel_j, 2])
            p_our, p_opp = (pb, ps) if is_long else (ps, pb)
        else:
            p_our, p_opp, pw = 0.33, 0.33, 0.34
        raw_unr = (float(c[j]) - ent) if is_long else (ent - float(c[j]))
        unr_r = (raw_unr - float(spr[j])) / risk
        if unr_r > peak_r: peak_r = unr_r
        pred_vol = float(np.clip(math.exp(float(d["X_full"][j, 13])), 0.1, 6.0))
        cont_r = predict_exit_net_np(exit_net, build_rust_exit_state_12(p_our, p_opp, pw, entry_prob, pred_vol, unr_r, peak_r, step_k, float(spr[j]) / risk)) if exit_net is not None else 0.0
        if step_k >= cfg.min_bars_before_exit:
            if ((p_opp >= cfg.flip_prob) and ((p_opp - p_our) >= cfg.flip_gap)) or (unr_r < -0.10 and cont_r < cfg.cut_val_thresh) or (unr_r >= cfg.min_lock_r and cont_r < cfg.profit_val_thresh):
                ex_px = float(o[j + 1]); r_raw = ((ex_px - ent) if is_long else (ent - ex_px)) / risk
                realized_gross += rem_frac * r_raw; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j + 1])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j + 1])
        if (not partial_taken) and cfg.partial_trigger_r > 0.0 and unr_r >= cfg.partial_trigger_r:
            ex_px = float(o[j + 1]); r_raw = ((ex_px - ent) if is_long else (ent - ex_px)) / risk
            realized_gross += cfg.partial_close_frac * r_raw; realized_cost1 += cfg.partial_close_frac * 0.5 * (sp_ent + float(spr[j + 1])) / risk
            rem_frac -= cfg.partial_close_frac; partial_taken = True
            be_sl = ent + 0.05 * risk if is_long else ent - 0.05 * risk; cur_sl = max(cur_sl, be_sl) if is_long else min(cur_sl, be_sl)
        if unr_r >= cfg.be_trigger_r:
            be_sl = ent + 0.05 * risk if is_long else ent - 0.05 * risk; cur_sl = max(cur_sl, be_sl) if is_long else min(cur_sl, be_sl)
        if unr_r >= cfg.trail_start_r:
            tr_sl = float(c[j]) - cfg.trail_dist_r * risk if is_long else float(c[j]) + cfg.trail_dist_r * risk
            cur_sl = max(cur_sl, tr_sl) if is_long else min(cur_sl, tr_sl)
        if unr_r >= cfg.runner_trigger_r and p_our >= cfg.runner_prob:
            new_tp = ent + cfg.runner_tp_r * risk if is_long else ent - cfg.runner_tp_r * risk
            cur_tp = max(cur_tp, new_tp) if is_long else min(cur_tp, new_tp)
    px_end = float(c[last_j]); r_raw = ((px_end - ent) if is_long else (ent - px_end)) / risk
    realized_gross += rem_frac * r_raw; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[last_j])) / risk
    return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[last_j])


def score_trades(r1, r2, years, ts_arr, span_years: float, syms=None, sessions=None) -> dict[str, Any]:
    n = len(r2)
    if n == 0:
        return {"trades": 0, "trades_per_year": 0.0, "trade_tier": "Insufficient", "win_rate_2x_pct": 0.0, "net_r_1x": 0.0, "net_r_2x": 0.0, "avg_r_per_trade_1x": 0.0, "avg_r_per_trade_2x": 0.0, "avg_rr_1x": None, "avg_rr_2x": None, "pf_1x": 0.0, "pf_2x": 0.0, "max_dd_2x_r": 0.0, "sharpe_daily_2x": 0.0, "pos_years_2x": 0, "by_year_2x": {}, "by_symbol_2x": {}, "by_session_2x": {}}
    def _stats(arr):
        w = arr[arr > 0]; ls = arr[arr < 0]
        return 100.0 * len(w) / len(arr), (float(w.mean() / abs(ls.mean())) if (len(w) > 0 and len(ls) > 0) else None), min(float(w.sum() / abs(ls.sum())) if len(ls) > 0 else 99.0, 99.0), float(arr.sum())
    wr1, rr1, pf1, net1 = _stats(r1); wr2, rr2, pf2, net2 = _stats(r2)
    eq = np.cumsum(r2); pk = np.maximum.accumulate(np.concatenate(([0.0], eq)))[1:]; max_dd = float(np.max(pk - eq)) if len(eq) else 0.0
    day_pnl: dict[int, float] = {}
    for tv, rv in zip(ts_arr, r2): dk = int(tv) // 86_400; day_pnl[dk] = day_pnl.get(dk, 0.0) + float(rv)
    dv = np.array(list(day_pnl.values()), dtype=np.float64); sharpe = float((dv.mean() / max(dv.std(), 1e-6)) * math.sqrt(252.0)) if len(dv) >= 5 else 0.0
    tpy = n / max(span_years, 0.25); tier = "HFT / Active Intraday" if tpy >= 500 else ("Active Swing" if tpy >= 100 else ("Selective" if tpy >= 30 else "Insufficient"))
    by_yr = {str(y): round(float(r2[years == y].sum()), 2) for y in sorted(set(int(v) for v in years))}
    by_sym = {}
    if syms is not None:
        sa = np.array(syms)
        for s in sorted(set(syms)): ms = sa == s; by_sym[s] = {"trades": int(ms.sum()), "net_r_1x": round(float(r1[ms].sum()), 2), "net_r_2x": round(float(r2[ms].sum()), 2)}
    by_sess = {}
    if sessions is not None:
        ssa = np.array(sessions)
        for sid, sn in {0: "asia", 1: "london", 2: "ny", 3: "roll_offhours"}.items():
            ms = ssa == sid
            if int(ms.sum()) > 0: by_sess[sn] = {"trades": int(ms.sum()), "net_r_1x": round(float(r1[ms].sum()), 2), "net_r_2x": round(float(r2[ms].sum()), 2)}
    return {
        "trades": int(n), "trades_per_year": round(tpy, 1), "trade_tier": tier, "win_rate_2x_pct": round(wr2, 2),
        "net_r_1x": round(net1, 2), "net_r_2x": round(net2, 2), "avg_r_per_trade_1x": round(net1 / n, 4), "avg_r_per_trade_2x": round(net2 / n, 4),
        "avg_rr_1x": round(rr1, 2) if rr1 is not None else None, "avg_rr_2x": round(rr2, 2) if rr2 is not None else None,
        "pf_1x": round(pf1, 3), "pf_2x": round(pf2, 3), "max_dd_2x_r": round(max_dd, 2), "sharpe_daily_2x": round(sharpe, 2),
        "pos_years_2x": sum(1 for v in by_yr.values() if v > 0.0), "by_year_2x": by_yr, "by_symbol_2x": by_sym, "by_session_2x": by_sess,
    }


def write_safetensors(path: pathlib.Path, tensors: dict[str, np.ndarray], metadata: dict[str, str]) -> int:
    header: dict[str, Any] = {"__metadata__": {k: str(v) for k, v in metadata.items()}}
    blobs: list[bytes] = []; offset = 0
    for name, arr in tensors.items():
        c_arr = np.ascontiguousarray(arr, dtype=np.float32); raw = c_arr.tobytes()
        header[name] = {"dtype": "F32", "shape": list(c_arr.shape), "data_offsets": [offset, offset + len(raw)]}
        blobs.append(raw); offset += len(raw)
    hb = json.dumps(header, separators=(",", ":")).encode("utf-8"); hb += b" " * ((8 - (len(hb) % 8)) % 8)
    with open(path, "wb") as f:
        f.write(struct.pack("<Q", len(hb))); f.write(hb)
        for b in blobs: f.write(b)
    return path.stat().st_size


def write_gguf_v3(path: pathlib.Path, kv_meta: dict[str, Any], tensors: dict[str, np.ndarray]) -> int:
    def _gs(s: str) -> bytes: b = s.encode("utf-8"); return struct.pack("<Q", len(b)) + b
    kv_chunks = []
    for k, v in kv_meta.items():
        if isinstance(v, str): kv_chunks.append(_gs(k) + struct.pack("<I", 8) + _gs(v))
        elif isinstance(v, int): kv_chunks.append(_gs(k) + struct.pack("<II", 4, max(0, v)))
        elif isinstance(v, float): kv_chunks.append(_gs(k) + struct.pack("<If", 6, v))
    t_infos, t_blobs, rel_off = [], [], 0
    for name, arr in tensors.items():
        c_arr = np.ascontiguousarray(arr, dtype=np.float32); raw = c_arr.tobytes()
        dims = list(reversed(c_arr.shape)) if c_arr.ndim > 0 else [1]
        info = bytearray(_gs(name) + struct.pack("<I", len(dims)))
        for d in dims: info += struct.pack("<Q", int(d))
        info += struct.pack("<IQ", 0, rel_off); t_infos.append(bytes(info))
        pad = (32 - (len(raw) % 32)) % 32; t_blobs.append(raw + b"\x00" * pad); rel_off += len(raw) + pad
    hdr = bytearray(b"GGUF" + struct.pack("<IQQ", 3, len(tensors), len(kv_chunks)))
    for c_k in kv_chunks: hdr += c_k
    for ti in t_infos: hdr += ti
    hdr += b"\x00" * ((32 - (len(hdr) % 32)) % 32)
    with open(path, "wb") as f:
        f.write(hdr)
        for b in t_blobs: f.write(b)
    return path.stat().st_size


def export_wave11_artifacts(teacher, student, exit_net, exit_cfg, operating_cfgs, oos_summary) -> dict[str, Any]:
    student_cpu = student.cpu().eval(); teacher_cpu = teacher.cpu().eval()
    rng = np.random.default_rng(1211); sample_x = rng.normal(0.0, 1.0, size=(4, FEAT_DIM)).astype(np.float32)
    with torch.no_grad():
        sl, sq, scv, smf = student_cpu(torch.from_numpy(sample_x))
        slf, sqf, scvf, smff = student_cpu(torch.from_numpy(sample_x * SIGN_MASK_72))
        sym_err = float(max(
            torch.max(torch.abs(sl - slf[:, [1, 0, 2]])).item(), torch.max(torch.abs(sq - sqf[:, [1, 0]])).item(),
            torch.max(torch.abs(scv - scvf[:, [1, 0]])).item(), torch.max(torch.abs(smf - smff[:, [1, 0]])).item(),
        ))
        assert sym_err < 1e-5, f"Student symmetry breach: {sym_err}"
    exit_sample_x = rng.normal(0.0, 0.8, size=(4, EXIT_FEAT_DIM)).astype(np.float64)
    exit_sample_y = [round(predict_exit_net_np(exit_net, row), 6) for row in exit_sample_x]
    sd = {k: v.detach().cpu().numpy().astype(np.float32) for k, v in student_cpu.state_dict().items()}
    n_s_params = int(sum(v.size for k, v in sd.items() if k != "sign_mask"))
    t_total, t_active = teacher_cpu.param_summary()

    payload = {
        "version": "nexus-v11-wave11-mega-mtf-edge-xl",
        "model_name": "Talyon-Nexus-v11-Wave11-MegaMTF-FalconMoE200M-EdgeXL",
        "feat_dim": FEAT_DIM, "n_freq": student_cpu.n_freq, "d_model": student_cpu.d_model, "n_loops": student_cpu.n_loops,
        "student_params": n_s_params, "teacher_params": t_total, "teacher_active_params": t_active,
        "sl_atr_mult": SL_MULT, "tp_atr_mult": TP_MULT, "horizon_bars": HORIZON_BARS,
        "skip_roll_hours_utc": [21, 22, 23, 0], "operating_points": operating_cfgs,
        "sign_mask": [round(float(v), 6) for v in sd["sign_mask"].reshape(-1)],
        "plr_freq": [round(float(v), 6) for v in sd["plr_freq"].reshape(-1)],
        "plr_proj_weight": [round(float(v), 6) for v in sd["plr_proj.weight"].reshape(-1)],
        "plr_proj_bias": [round(float(v), 6) for v in sd["plr_proj.bias"].reshape(-1)],
        "loop_norm_w": [round(float(v), 6) for v in sd["loop_norm_w"].reshape(-1)],
        "loop_fc1_a_weight": [round(float(v), 6) for v in sd["loop_fc1_a.weight"].reshape(-1)],
        "loop_fc1_a_bias": [round(float(v), 6) for v in sd["loop_fc1_a.bias"].reshape(-1)],
        "loop_fc1_b_weight": [round(float(v), 6) for v in sd["loop_fc1_b.weight"].reshape(-1)],
        "loop_fc1_b_bias": [round(float(v), 6) for v in sd["loop_fc1_b.bias"].reshape(-1)],
        "loop_fc2_weight": [round(float(v), 6) for v in sd["loop_fc2.weight"].reshape(-1)],
        "loop_fc2_bias": [round(float(v), 6) for v in sd["loop_fc2.bias"].reshape(-1)],
        "loop_gate_weight": [round(float(v), 6) for v in sd["loop_gate.weight"].reshape(-1)],
        "loop_gate_bias": [round(float(v), 6) for v in sd["loop_gate.bias"].reshape(-1)],
        "head_cls_weight": [round(float(v), 6) for v in sd["head_cls.weight"].reshape(-1)],
        "head_cls_bias": [round(float(v), 6) for v in sd["head_cls.bias"].reshape(-1)],
        "head_q_weight": [round(float(v), 6) for v in sd["head_q.weight"].reshape(-1)],
        "head_q_bias": [round(float(v), 6) for v in sd["head_q.bias"].reshape(-1)],
        "head_cvar_weight": [round(float(v), 6) for v in sd["head_cvar.weight"].reshape(-1)],
        "head_cvar_bias": [round(float(v), 6) for v in sd["head_cvar.bias"].reshape(-1)],
        "head_mfe_weight": [round(float(v), 6) for v in sd["head_mfe.weight"].reshape(-1)],
        "head_mfe_bias": [round(float(v), 6) for v in sd["head_mfe.bias"].reshape(-1)],
        "skip_cls_weight": [round(float(v), 6) for v in sd["skip_cls.weight"].reshape(-1)],
        "skip_cls_bias": [round(float(v), 6) for v in sd["skip_cls.bias"].reshape(-1)],
        "skip_q_weight": [round(float(v), 6) for v in sd["skip_q.weight"].reshape(-1)],
        "skip_q_bias": [round(float(v), 6) for v in sd["skip_q.bias"].reshape(-1)],
        "exit_policy": {
            "min_bars_before_exit": exit_cfg.min_bars_before_exit, "flip_prob": exit_cfg.flip_prob, "flip_gap": exit_cfg.flip_gap,
            "cut_val_thresh": exit_cfg.cut_val_thresh, "profit_val_thresh": exit_cfg.profit_val_thresh, "min_lock_r": exit_cfg.min_lock_r,
            "be_trigger_r": exit_cfg.be_trigger_r, "trail_start_r": exit_cfg.trail_start_r, "trail_dist_r": exit_cfg.trail_dist_r,
            "runner_trigger_r": exit_cfg.runner_trigger_r, "runner_prob": exit_cfg.runner_prob, "runner_tp_r": exit_cfg.runner_tp_r,
            "l2_toxic_lock_thresh": 0.65, "partial_trigger_r": exit_cfg.partial_trigger_r, "partial_close_frac": exit_cfg.partial_close_frac,
            "value_net": {
                "feat_dim": EXIT_FEAT_DIM, "hidden_dim": int(exit_net["hidden_dim"]),
                "mean": [round(float(v), 6) for v in exit_net["mean"]], "std": [round(float(v), 6) for v in exit_net["std"]],
                "w1": [round(float(v), 6) for v in exit_net["w1"].reshape(-1)], "b1": [round(float(v), 6) for v in exit_net["b1"].reshape(-1)],
                "w2": [round(float(v), 6) for v in exit_net["w2"].reshape(-1)], "b2": round(float(exit_net["b2"]), 6),
                "w_skip": [round(float(v), 6) for v in exit_net["w_skip"].reshape(-1)],
            },
        },
        "oos_summary": oos_summary,
        "parity_sample_x": [[round(float(v), 6) for v in row] for row in sample_x],
        "parity_sample_logits": [[round(float(v), 6) for v in row] for row in sl.numpy()],
        "parity_sample_q": [[round(float(v), 6) for v in row] for row in sq.numpy()],
        "parity_sample_cvar": [[round(float(v), 6) for v in row] for row in scv.numpy()],
        "parity_sample_mfe": [[round(float(v), 6) for v in row] for row in smf.numpy()],
        "exit_parity_sample_x": [[round(float(v), 6) for v in row] for row in exit_sample_x],
        "exit_parity_sample_y": exit_sample_y,
    }
    json_p = OUT_DIR / "nexus_v11_wave11_edge_xl.json"
    json_p.write_text(json.dumps(payload, separators=(",", ":")), encoding="utf-8")
    st_tensors = dict(sd)
    for ek in ("mean", "std", "w1", "b1", "w2", "w_skip"):
        st_tensors[f"exit_value_net.{ek}"] = np.asarray(exit_net[ek], dtype=np.float32)
    st_tensors["exit_value_net.b2"] = np.asarray([exit_net["b2"]], dtype=np.float32)
    st_sz = write_safetensors(OUT_DIR / "nexus_v11_wave11_edge_xl.safetensors", st_tensors, {"architecture": "Talyon-Nexus-v11-Wave11-EdgeXL", "params": str(n_s_params), "license": "MIT"})
    gguf_sz = write_gguf_v3(OUT_DIR / "nexus_v11_wave11_edge_xl.gguf", {"general.architecture": "talyon-nexus-v11-edge-xl", "general.name": "Talyon-Nexus-v11-Wave11-EdgeXL", "general.license": "MIT", "nexus.feat_dim": FEAT_DIM, "nexus.d_model": student_cpu.d_model, "nexus.n_loops": student_cpu.n_loops}, st_tensors)
    return {"teacher_total_params": t_total, "teacher_active_params": t_active, "student_params": n_s_params, "sym_err": sym_err, "student_json_kb": round(json_p.stat().st_size / 1024.0, 1), "student_safetensors_kb": round(st_sz / 1024.0, 1), "student_gguf_kb": round(gguf_sz / 1024.0, 1)}


# ------------------------------------------------------------------ 4. Loader, 4-Stream Batching & 6-Year Walk-Forward

def load_wave11_markets():
    env_h1 = os.environ.get("WAVE11_H1_NPZ", "").strip()
    env_m15 = os.environ.get("WAVE11_M15_NPZ", "").strip()
    env_macro = os.environ.get("WAVE11_MACRO_NPZ", "").strip()
    h1_npz = pathlib.Path(env_h1) if (env_h1 and pathlib.Path(env_h1).is_file()) else None
    m15_npz = pathlib.Path(env_m15) if (env_m15 and pathlib.Path(env_m15).is_file()) else None
    macro_npz = pathlib.Path(env_macro) if (env_macro and pathlib.Path(env_macro).is_file()) else None
    root = pathlib.Path("/kaggle/input")
    if (h1_npz is None or m15_npz is None or macro_npz is None) and root.exists():
        for p in root.rglob("*"):
            if not p.is_file(): continue
            if h1_npz is None and p.name == "mega_24markets_h1.npz": h1_npz = p
            elif m15_npz is None and p.name == "mega_24markets_m15.npz": m15_npz = p
            elif macro_npz is None and p.name == "daily_45markets.npz": macro_npz = p
    daily_raw, macro_table = load_daily_archive_and_macro(macro_npz)
    print(f"Loaded 30-Year Daily Back-Data ({len(daily_raw)} markets) + Macro ({len(macro_table)} indicators) from: {macro_npz}", flush=True)
    m15_by_sym = {}
    if m15_npz is not None:
        zm = np.load(m15_npz, allow_pickle=False)
        for sym in sorted({k.split("__")[0] for k in zm.files if "__ts" in k}):
            m15_by_sym[sym] = {fld: zm[f"{sym}__{fld}"] for fld in ("ts", "o", "h", "l", "c", "tick_count", "median_spread", "tick_cvd") if f"{sym}__{fld}" in zm.files}
    panels = {}
    if h1_npz is not None:
        zh = np.load(h1_npz, allow_pickle=False)
        for sym in sorted({k.split("__")[0] for k in zh.files if "__ts" in k}):
            panel = build_symbol_base_panel(sym, zh[f"{sym}__ts"], zh[f"{sym}__o"], zh[f"{sym}__h"], zh[f"{sym}__l"], zh[f"{sym}__c"], zh[f"{sym}__tick_count"], zh[f"{sym}__median_spread"], zh[f"{sym}__tick_cvd"], m15_by_sym.get(sym), daily_raw, macro_table)
            if panel is not None:
                panels[sym] = panel
                has_d1 = DAILY_BACKDATA_MAP.get(sym, sym) in daily_raw
                print(f"  [{sym:7s}] H1={len(panel['ts']):6,d} | M15={'YES' if sym in m15_by_sym else 'NO '} | D1-30yr={'YES' if has_d1 else 'H1 '} | med_2x_spr_r={float(np.median(panel['spr2x_r'])):.4f}", flush=True)
    enrich_cross_asset_synchronous(panels)
    return panels


def _is_liquid_session(sym: str, ts_val: int) -> bool:
    if sym in CRYPTO_SYMS: return True
    return ((ts_val // 3600) % 24) not in (21, 22, 23, 0)


def _gather_4stream_batch(stream_pack, sym_ids, abs_idxs):
    B = len(abs_idxs)
    b_m15 = np.zeros((B, M15_LEN, M15_CH), dtype=np.float32)
    b_h1 = np.zeros((B, H1_LEN, H1_CH), dtype=np.float32)
    b_h4 = np.zeros((B, H4_LEN, H4_CH), dtype=np.float32)
    b_d1 = np.zeros((B, D1_LEN, D1_CH), dtype=np.float32)
    for s_id in np.unique(sym_ids):
        mask = sym_ids == s_id; bi = abs_idxs[mask]
        sp = stream_pack[int(s_id)]
        b_m15[mask] = _gather_window_1d(sp["m15_stream"], sp["m15_idx_full"][bi], M15_LEN)
        b_h1[mask] = _gather_window_1d(sp["h1_stream"], bi, H1_LEN)
        b_h4[mask] = _gather_window_1d(sp["h4_stream"], sp["h4_idx_full"][bi], H4_LEN)
        b_d1[mask] = _gather_window_1d(sp["d1_stream"], sp["d1_idx_full"][bi], D1_LEN)
    return torch.from_numpy(b_m15), torch.from_numpy(b_h1), torch.from_numpy(b_h4), torch.from_numpy(b_d1)


def _update_ema(ema_model: nn.Module, model: nn.Module, decay: float = 0.992) -> None:
    src = model.module if isinstance(model, nn.DataParallel) else model
    with torch.no_grad():
        for p_e, p in zip(ema_model.parameters(), src.parameters()):
            p_e.mul_(decay).add_(p, alpha=1.0 - decay)


def fit_fold_models(panels, ts_train_end: int, seed: int):
    sym_list = sorted(panels.keys()); stream_pack = [panels[s] for s in sym_list]
    X_l, sid_l, abs_l, lr2_l, sr2_l, lmfe_l, lmae_l, smfe_l, smae_l, lr12_l, sr12_l, lcln_l, scln_l, w_l = [], [], [], [], [], [], [], [], [], [], [], [], [], []
    half_life_sec = 4.5 * 365.25 * 86_400.0; ln2 = math.log(2.0)

    for s_id, sym in enumerate(sym_list):
        d = panels[sym]; hr = (d["ts"] // 3600) % 24
        liq = np.ones(len(hr), dtype=bool) if sym in CRYPTO_SYMS else (~np.isin(hr, [21, 22, 23, 0]))
        idxs = np.flatnonzero((d["ts_exit"] < ts_train_end) & liq & (d["spr2x_r"] <= 0.24) & (d["spr_spike"] <= 2.25))
        if len(idxs) < 250: continue
        w_rec = np.clip(np.exp(-ln2 * np.maximum(0.0, (ts_train_end - d["ts"][idxs]).astype(np.float64)) / half_life_sec), 0.25, 1.0).astype(np.float32)
        X_l.append(d["X"][idxs]); sid_l.append(np.full(len(idxs), s_id, dtype=np.int32)); abs_l.append((idxs + d["start"]).astype(np.int64))
        lr2_l.append(d["lr2"][idxs]); sr2_l.append(d["sr2"][idxs])
        lmfe_l.append(d["lmfe"][idxs]); lmae_l.append(d["lmae"][idxs]); smfe_l.append(d["smfe"][idxs]); smae_l.append(d["smae"][idxs])
        lr12_l.append(d["lr12"][idxs]); sr12_l.append(d["sr12"][idxs]); lcln_l.append(d["lcln"][idxs]); scln_l.append(d["scln"][idxs]); w_l.append(w_rec)

    X_tr = np.concatenate(X_l); sid_tr = np.concatenate(sid_l); abs_tr = np.concatenate(abs_l)
    lr2_tr = np.clip(np.concatenate(lr2_l), -1.8, 2.6).astype(np.float32); sr2_tr = np.clip(np.concatenate(sr2_l), -1.8, 2.6).astype(np.float32)
    lmfe_tr = np.concatenate(lmfe_l); smfe_tr = np.concatenate(smfe_l)
    mm_tr = np.column_stack([lmfe_tr, np.concatenate(lmae_l), smfe_tr, np.concatenate(smae_l)]).astype(np.float32)
    r12_tr = np.column_stack([np.concatenate(lr12_l), np.concatenate(sr12_l)]).astype(np.float32)
    cln_tr = np.column_stack([np.concatenate(lcln_l), np.concatenate(scln_l)]).astype(np.float32)
    w_tr = np.concatenate(w_l); w_tr = (w_tr / np.mean(w_tr)).astype(np.float32)

    torch.manual_seed(seed)
    base_teacher = NexusV12MegaMtfFalconMoE(use_ckpt=(not USE_XLA)).to(DEVICE)
    ema_teacher = copy.deepcopy(base_teacher).eval()
    teacher = nn.DataParallel(base_teacher) if N_GPUS >= 2 else base_teacher
    opt = torch.optim.AdamW(base_teacher.parameters(), lr=3.5e-4, weight_decay=2.0e-2, betas=(0.9, 0.98))

    has_accel = torch.cuda.is_available() or USE_XLA
    vram_gb = (torch.cuda.get_device_properties(0).total_memory / (1024 ** 3)) if torch.cuda.is_available() else 0.0
    epochs = 6 if has_accel else 1
    if USE_XLA: bs, grad_accum = 256, 2
    elif N_GPUS >= 2: bs, grad_accum = 256, 2
    elif torch.cuda.is_available() and vram_gb <= 10.5: bs, grad_accum = 64, 8
    elif torch.cuda.is_available(): bs, grad_accum = 128, 4
    else: bs, grad_accum = 64, 2
    per_ep_cap = 220_000 if has_accel else 16_000
    total_steps = epochs * max(1, (min(len(X_tr), per_ep_cap) // bs) // grad_accum)
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=5.0e-4, total_steps=total_steps + 10, pct_start=0.15)
    use_scaler = USE_AMP and (not USE_BF16_CUDA)
    scaler = torch.amp.GradScaler("cuda", enabled=use_scaler)

    Q_np = np.column_stack([lr2_tr, sr2_tr]).astype(np.float32)
    Y_np = np.where((lr2_tr > 0.25) & (lr2_tr > sr2_tr + 0.15), 0, np.where((sr2_tr > 0.25) & (sr2_tr > lr2_tr + 0.15), 1, 2)).astype(np.int64)
    rng_t = np.random.default_rng(seed)

    for _ in range(epochs):
        teacher.train(); perm = rng_t.permutation(len(X_tr))[: min(len(X_tr), per_ep_cap)]
        opt.zero_grad(set_to_none=True); acc_c = 0
        for i in range(0, len(perm), bs):
            idx = perm[i : i + bs]
            if len(idx) < (bs if USE_XLA else 16): continue
            flip = rng_t.random(len(idx)) < 0.5
            xb_np = X_tr[idx].copy() + rng_t.normal(0.0, 0.015, size=(len(idx), FEAT_DIM)).astype(np.float32)
            sm15, sh1, sh4, sd1 = _gather_4stream_batch(stream_pack, sid_tr[idx], abs_tr[idx])
            qb_np = Q_np[idx].copy(); mmb_np = mm_tr[idx].copy(); r12_np = r12_tr[idx].copy(); cln_np = cln_tr[idx].copy(); yb_np = Y_np[idx].copy()
            if np.any(flip):
                fm = torch.from_numpy(flip)
                xb_np[flip] *= SIGN_MASK_72
                sm15[fm] *= torch.from_numpy(M15_SIGN_8); sh1[fm] *= torch.from_numpy(H1_SIGN_12)
                sh4[fm] *= torch.from_numpy(H4_SIGN_8); sd1[fm] *= torch.from_numpy(D1_SIGN_10)
                qb_np[flip] = qb_np[flip][:, [1, 0]]; mmb_np[flip] = mmb_np[flip][:, [2, 3, 0, 1]]
                r12_np[flip] = r12_np[flip][:, [1, 0]]; cln_np[flip] = cln_np[flip][:, [1, 0]]
                yb_f = yb_np[flip]; yb_np[flip] = np.where(yb_f == 0, 1, np.where(yb_f == 1, 0, 2))
            xb = torch.from_numpy(xb_np).to(DEVICE, non_blocking=True)
            sm15 = sm15.to(DEVICE, non_blocking=True); sh1 = sh1.to(DEVICE, non_blocking=True)
            sh4 = sh4.to(DEVICE, non_blocking=True); sd1 = sd1.to(DEVICE, non_blocking=True)
            qb = torch.from_numpy(qb_np).to(DEVICE, non_blocking=True); mmb = torch.from_numpy(mmb_np).to(DEVICE, non_blocking=True)
            r12b = torch.from_numpy(r12_np).to(DEVICE, non_blocking=True); clnb = torch.from_numpy(cln_np).to(DEVICE, non_blocking=True)
            yb = torch.from_numpy(yb_np).to(DEVICE, non_blocking=True); wb = torch.from_numpy(w_tr[idx]).to(DEVICE, non_blocking=True)
            with _autocast_ctx():
                lf, qf, mmf, r12f, clnf, lm, qm, lb_loss = base_teacher.forward_single(xb, sm15, sh1, sh4, sd1) if N_GPUS < 2 else teacher(xb, sm15, sh1, sh4, sd1)
                q_mean_f = qf.mean(dim=-1); q_mean_m = qm.mean(dim=-1)
                loss = (
                    1.15 * (F.smooth_l1_loss(q_mean_f, qb, beta=0.45, reduction="none").mean(dim=-1) * wb).mean()
                    + 0.90 * pinball_quantile_loss(qf, qb, wb)
                    + 0.22 * (F.smooth_l1_loss(mmf, mmb, beta=0.50, reduction="none").mean(dim=-1) * wb).mean()
                    + 0.18 * (F.smooth_l1_loss(r12f, r12b, beta=0.45, reduction="none").mean(dim=-1) * wb).mean()
                    + 0.22 * (F.binary_cross_entropy_with_logits(clnf, clnb, reduction="none").mean(dim=-1) * wb).mean()
                    + 0.40 * (F.cross_entropy(lf, yb, label_smoothing=0.04, reduction="none") * wb).mean()
                    + 0.25 * F.smooth_l1_loss(q_mean_m, q_mean_f.detach(), beta=0.45)
                    + 0.12 * F.kl_div(F.log_softmax(lm, dim=-1), F.softmax(lf.detach(), dim=-1), reduction="batchmean")
                    + 0.015 * lb_loss.mean()
                ) / float(grad_accum)
            if use_scaler: scaler.scale(loss).backward()
            else: loss.backward()
            acc_c += 1
            if acc_c >= grad_accum:
                if use_scaler: scaler.unscale_(opt); torch.nn.utils.clip_grad_norm_(base_teacher.parameters(), 1.0); scaler.step(opt); scaler.update()
                else: torch.nn.utils.clip_grad_norm_(base_teacher.parameters(), 1.0); opt.step()
                opt.zero_grad(set_to_none=True); acc_c = 0
                sched.step(); _update_ema(ema_teacher, teacher, decay=0.992); _xla_sync()

    del teacher, base_teacher; teacher = ema_teacher.eval()
    if torch.cuda.is_available(): torch.cuda.empty_cache()

    # 2. Multi-Family Distributional GBDT Stack
    rng_g = np.random.default_rng(seed + 101); cap_g = min(len(X_tr), 320_000)
    g_idx = rng_g.choice(len(X_tr), size=cap_g, replace=False) if len(X_tr) > cap_g else np.arange(len(X_tr))
    Xg = np.vstack([X_tr[g_idx], X_tr[g_idx] * SIGN_MASK_72])
    yg = np.concatenate([lr2_tr[g_idx], sr2_tr[g_idx]]); ymfe = np.concatenate([lmfe_tr[g_idx], smfe_tr[g_idx]])
    wg = np.concatenate([w_tr[g_idx], w_tr[g_idx]])
    q_models = []
    for k, (md, nl, ne, lr) in enumerate([(4, 15, 280, 0.045), (6, 31, 320, 0.036), (8, 63, 300, 0.030), (10, 111, 260, 0.025)]):
        mdl = lgb.LGBMRegressor(objective="huber", alpha=0.5, max_depth=md, num_leaves=nl, n_estimators=ne, learning_rate=lr, min_child_samples=120, subsample=0.8, colsample_bytree=0.70, reg_lambda=10.0, random_state=seed + 30 * k, n_jobs=-1, verbose=-1) if HAS_LGB else HistGradientBoostingRegressor(max_depth=md, max_leaf_nodes=nl, max_iter=180, learning_rate=lr, l2_regularization=10.0, random_state=seed + 30 * k)
        mdl.fit(Xg, yg, sample_weight=wg); q_models.append(mdl)
    hgb = HistGradientBoostingRegressor(max_depth=7, max_leaf_nodes=47, max_iter=220, learning_rate=0.04, l2_regularization=12.0, random_state=seed + 299)
    hgb.fit(Xg, yg, sample_weight=wg); q_models.append(hgb)
    if HAS_LGB:
        lgb_cvar = lgb.LGBMRegressor(objective="quantile", alpha=0.18, max_depth=6, num_leaves=31, n_estimators=220, learning_rate=0.04, min_child_samples=150, subsample=0.8, colsample_bytree=0.70, reg_lambda=8.0, random_state=seed + 311, n_jobs=-1, verbose=-1); lgb_cvar.fit(Xg, yg, sample_weight=wg)
        lgb_mfe = lgb.LGBMRegressor(objective="huber", alpha=0.6, max_depth=6, num_leaves=31, n_estimators=220, learning_rate=0.04, min_child_samples=150, subsample=0.8, colsample_bytree=0.70, reg_lambda=8.0, random_state=seed + 312, n_jobs=-1, verbose=-1); lgb_mfe.fit(Xg, ymfe, sample_weight=wg)
    else:
        lgb_cvar = lgb_mfe = None
    gbdt_bundle = {"q_models": q_models, "cvar": lgb_cvar, "mfe": lgb_mfe}

    # 3. Distill Model-Souped 2.47M Pure-Rust `NexusV11EdgeXLStudent` from the ~200M 4-Timeframe Teacher!
    cap_d = min(len(X_tr), 240_000 if has_accel else 60_000)
    d_idx = rng_g.choice(len(X_tr), size=cap_d, replace=False) if len(X_tr) > cap_d else np.arange(len(X_tr))
    X_dist = X_tr[d_idx]; sid_dist = sid_tr[d_idx]; abs_dist = abs_tr[d_idx]; w_dist = w_tr[d_idx]
    t_logits_l, t_q_l, t_cvar_l, t_mfe_l = [], [], [], []
    t_eval_bs = 256 if (USE_XLA or N_GPUS >= 2) else 128
    with torch.no_grad():
        for i in range(0, len(X_dist), t_eval_bs):
            n_real = min(t_eval_bs, len(X_dist) - i); xb_np = X_dist[i : i + n_real]
            sm15, sh1, sh4, sd1 = _gather_4stream_batch(stream_pack, sid_dist[i : i + n_real], abs_dist[i : i + n_real])
            if USE_XLA and n_real < t_eval_bs:
                pn = t_eval_bs - n_real
                xb_np = np.concatenate([xb_np, np.zeros((pn, FEAT_DIM), dtype=np.float32)], axis=0)
                sm15 = torch.cat([sm15, torch.zeros((pn, M15_LEN, M15_CH))], dim=0); sh1 = torch.cat([sh1, torch.zeros((pn, H1_LEN, H1_CH))], dim=0)
                sh4 = torch.cat([sh4, torch.zeros((pn, H4_LEN, H4_CH))], dim=0); sd1 = torch.cat([sd1, torch.zeros((pn, D1_LEN, D1_CH))], dim=0)
            with _autocast_ctx():
                lf, qf, mmf, _, _, _, _, _ = teacher(torch.from_numpy(xb_np).to(DEVICE), sm15.to(DEVICE), sh1.to(DEVICE), sh4.to(DEVICE), sd1.to(DEVICE))
            _xla_sync()
            t_logits_l.append(lf[:n_real].float().cpu().numpy()); t_q_l.append(qf[:n_real].float().mean(dim=-1).cpu().numpy())
            t_cvar_l.append((0.5 * (qf[:n_real, :, 0] + qf[:n_real, :, 1])).float().cpu().numpy()); t_mfe_l.append(mmf[:n_real, [0, 2]].float().cpu().numpy())
    t_logits = np.vstack(t_logits_l); t_q_nn = np.vstack(t_q_l); t_cvar_nn = np.vstack(t_cvar_l); t_mfe_nn = np.vstack(t_mfe_l)

    X_df = X_dist * SIGN_MASK_72
    g_qb = np.mean([m.predict(X_dist) for m in q_models], axis=0); g_qs = np.mean([m.predict(X_df) for m in q_models], axis=0)
    t_q_ens = (0.50 * t_q_nn + 0.50 * np.column_stack([g_qb, g_qs])).astype(np.float32)
    t_cvar = (0.50 * t_cvar_nn + 0.50 * np.column_stack([lgb_cvar.predict(X_dist), lgb_cvar.predict(X_df)])).astype(np.float32) if lgb_cvar is not None else t_cvar_nn.astype(np.float32)
    t_mfe = (0.50 * t_mfe_nn + 0.50 * np.column_stack([lgb_mfe.predict(X_dist), lgb_mfe.predict(X_df)])).astype(np.float32) if lgb_mfe is not None else t_mfe_nn.astype(np.float32)
    t_probs_soft = torch.softmax(torch.from_numpy(t_logits) / 1.15, dim=-1).numpy().astype(np.float32)

    torch.manual_seed(seed + 505)
    base_init = NexusV11EdgeXLStudent(feat_dim=FEAT_DIM, n_freq=8, d_model=512, n_loops=6).to(DEVICE)
    soup_states = []; n_soup = 2 if has_accel else 1; s_epochs = 10 if has_accel else 4; s_bs = 2048
    for sp_k in range(n_soup):
        student = copy.deepcopy(base_init); ema_student = copy.deepcopy(student).eval()
        opt_s = torch.optim.AdamW(student.parameters(), lr=1.1e-3 * (0.95 ** sp_k), weight_decay=5e-3)
        sched_s = torch.optim.lr_scheduler.CosineAnnealingLR(opt_s, T_max=s_epochs, eta_min=8e-5)
        scaler_s = torch.amp.GradScaler("cuda", enabled=use_scaler)
        rng_s = np.random.default_rng(seed + 606 + 77 * sp_k)
        for _ in range(s_epochs):
            student.train(); perm = rng_s.permutation(len(X_dist))
            for i in range(0, len(perm), s_bs):
                idx = perm[i : i + s_bs]
                if len(idx) < (s_bs if USE_XLA else 64): continue
                flip = rng_s.random(len(idx)) < 0.5
                xb_np = X_dist[idx].copy(); pd_np = t_probs_soft[idx].copy(); qd_np = t_q_ens[idx].copy()
                cv_np = t_cvar[idx].copy(); mf_np = t_mfe[idx].copy(); qt_np = Q_np[d_idx[idx]].copy()
                if np.any(flip):
                    xb_np[flip] *= SIGN_MASK_72; pd_np[flip] = pd_np[flip][:, [1, 0, 2]]
                    qd_np[flip] = qd_np[flip][:, [1, 0]]; cv_np[flip] = cv_np[flip][:, [1, 0]]
                    mf_np[flip] = mf_np[flip][:, [1, 0]]; qt_np[flip] = qt_np[flip][:, [1, 0]]
                xb = torch.from_numpy(xb_np).to(DEVICE, non_blocking=True); wb = torch.from_numpy(w_dist[idx]).to(DEVICE, non_blocking=True)
                xb[:, 42:48] = xb[:, 42:48] * (1.0 - torch.from_numpy((rng_s.random((len(idx), 1)) < 0.25).astype(np.float32)).to(DEVICE))
                xb[:, 48:58] = xb[:, 48:58] * (1.0 - torch.from_numpy((rng_s.random((len(idx), 1)) < 0.25).astype(np.float32)).to(DEVICE))
                xb[:, 58:66] = xb[:, 58:66] * (1.0 - torch.from_numpy((rng_s.random((len(idx), 1)) < 0.25).astype(np.float32)).to(DEVICE))
                opt_s.zero_grad(set_to_none=True)
                with _autocast_ctx():
                    sl, sq, scv, smf = student._one(xb)
                    loss_s = (
                        1.25 * (F.smooth_l1_loss(sq, torch.from_numpy(qd_np).to(DEVICE), beta=0.30, reduction="none").mean(dim=-1) * wb).mean()
                        + 0.35 * (F.smooth_l1_loss(sq, torch.from_numpy(qt_np).to(DEVICE), beta=0.45, reduction="none").mean(dim=-1) * wb).mean()
                        + 0.55 * (F.kl_div(F.log_softmax(sl, dim=-1), torch.from_numpy(pd_np).to(DEVICE), reduction="none").sum(dim=-1) * wb).mean()
                        + 0.30 * (F.smooth_l1_loss(scv, torch.from_numpy(cv_np).to(DEVICE), beta=0.40, reduction="none").mean(dim=-1) * wb).mean()
                        + 0.20 * (F.smooth_l1_loss(smf, torch.from_numpy(mf_np).to(DEVICE), beta=0.50, reduction="none").mean(dim=-1) * wb).mean()
                    )
                if use_scaler: scaler_s.scale(loss_s).backward(); scaler_s.unscale_(opt_s); torch.nn.utils.clip_grad_norm_(student.parameters(), 1.0); scaler_s.step(opt_s); scaler_s.update()
                else: loss_s.backward(); torch.nn.utils.clip_grad_norm_(student.parameters(), 1.0); opt_s.step()
                _update_ema(ema_student, student, decay=0.988); _xla_sync()
            sched_s.step()
        soup_states.append({k: v.detach().cpu().clone() for k, v in ema_student.state_dict().items()})
        del student, ema_student

    avg_sd = {k: (sum(st[k] for st in soup_states) / float(len(soup_states)) if soup_states[0][k].is_floating_point() else soup_states[0][k]) for k in soup_states[0]}
    student = base_init; student.load_state_dict(avg_sd); student = student.to(DEVICE).eval()

    train_probs: dict[str, np.ndarray] = {}; s_eval_bs = 4096
    with torch.no_grad():
        for sym, d in panels.items():
            X_s = d["X"]; ps_l = []
            for i in range(0, len(X_s), s_eval_bs):
                n_real = min(s_eval_bs, len(X_s) - i); xb_np = X_s[i : i + n_real]
                if USE_XLA and n_real < s_eval_bs: xb_np = np.concatenate([xb_np, np.zeros((s_eval_bs - n_real, FEAT_DIM), dtype=np.float32)], axis=0)
                with _autocast_ctx(): sl, _, _, _ = student(torch.from_numpy(xb_np).to(DEVICE))
                _xla_sync(); ps_l.append(F.softmax(sl[:n_real].float(), dim=-1).cpu().numpy())
            train_probs[sym] = np.vstack(ps_l)

    exit_net = train_exit_critic_v3(panels, train_probs, ts_train_end, seed + 707)
    return teacher, gbdt_bundle, student, exit_net, train_probs


def score_subset(panels, idxs_by_sym, teacher, gbdt_bundle, student, probs_full_by_sym, use_student_only: bool = False):
    out = {}; teacher.eval(); student.eval()
    q_models = gbdt_bundle["q_models"]; lgb_cvar = gbdt_bundle["cvar"]; lgb_mfe = gbdt_bundle["mfe"]
    s_eval_bs = 4096; t_eval_bs = 256 if (USE_XLA or N_GPUS >= 2) else 128
    for sym, idxs in idxs_by_sym.items():
        if len(idxs) == 0: continue
        d = panels[sym]; probs_full = probs_full_by_sym[sym]; X_sub = d["X"][idxs]
        if use_student_only:
            with torch.no_grad():
                ql, cvl, mfl = [], [], []
                for i in range(0, len(X_sub), s_eval_bs):
                    n_real = min(s_eval_bs, len(X_sub) - i); xb_np = X_sub[i : i + n_real]
                    if USE_XLA and n_real < s_eval_bs: xb_np = np.concatenate([xb_np, np.zeros((s_eval_bs - n_real, FEAT_DIM), dtype=np.float32)], axis=0)
                    with _autocast_ctx(): _, sq, scv, smf = student(torch.from_numpy(xb_np).to(DEVICE))
                    _xla_sync(); ql.append(sq[:n_real].float().cpu().numpy()); cvl.append(scv[:n_real].float().cpu().numpy()); mfl.append(smf[:n_real].float().cpu().numpy())
                q_ens = np.vstack(ql); cvar = np.vstack(cvl); mfe = np.vstack(mfl)
            out[sym] = {"q": q_ens, "cvar": cvar, "mfe": mfe, "clean": np.full_like(q_ens, 0.35), "std": np.zeros_like(q_ens), "agree": np.ones(len(idxs), dtype=bool), "probs_full": probs_full}
        else:
            abs_i = (idxs + d["start"]).astype(np.int64); sids = np.zeros(len(idxs), dtype=np.int32); sp = [d]
            with torch.no_grad():
                q6_l, q3_l, cv_l, mf_l, cl_l = [], [], [], [], []
                for i in range(0, len(X_sub), t_eval_bs):
                    n_real = min(t_eval_bs, len(X_sub) - i); xb_np = X_sub[i : i + n_real]
                    sm15, sh1, sh4, sd1 = _gather_4stream_batch(sp, sids[i : i + n_real], abs_i[i : i + n_real])
                    if USE_XLA and n_real < t_eval_bs:
                        pn = t_eval_bs - n_real
                        xb_np = np.concatenate([xb_np, np.zeros((pn, FEAT_DIM), dtype=np.float32)], axis=0)
                        sm15 = torch.cat([sm15, torch.zeros((pn, M15_LEN, M15_CH))], dim=0); sh1 = torch.cat([sh1, torch.zeros((pn, H1_LEN, H1_CH))], dim=0)
                        sh4 = torch.cat([sh4, torch.zeros((pn, H4_LEN, H4_CH))], dim=0); sd1 = torch.cat([sd1, torch.zeros((pn, D1_LEN, D1_CH))], dim=0)
                    with _autocast_ctx():
                        _, qf, mmf, _, clnf, _, qm, _ = teacher(torch.from_numpy(xb_np).to(DEVICE), sm15.to(DEVICE), sh1.to(DEVICE), sh4.to(DEVICE), sd1.to(DEVICE))
                    _xla_sync()
                    q6_l.append(qf[:n_real].float().mean(dim=-1).cpu().numpy()); q3_l.append(qm[:n_real].float().mean(dim=-1).cpu().numpy())
                    cv_l.append((0.5 * (qf[:n_real, :, 0] + qf[:n_real, :, 1])).float().cpu().numpy()); mf_l.append(mmf[:n_real, [0, 2]].float().cpu().numpy())
                    cl_l.append(torch.sigmoid(clnf[:n_real].float()).cpu().numpy())
                q_nn = np.vstack(q6_l); q_mid = np.vstack(q3_l); cvar_nn = np.vstack(cv_l); mfe_nn = np.vstack(mf_l); clean_p = np.vstack(cl_l)
            X_sf = X_sub * SIGN_MASK_72
            g_b = np.stack([m.predict(X_sub) for m in q_models], axis=0); g_s = np.stack([m.predict(X_sf) for m in q_models], axis=0)
            q_gb = np.column_stack([g_b.mean(axis=0), g_s.mean(axis=0)]).astype(np.float32)
            q_std = (np.column_stack([g_b.std(axis=0), g_s.std(axis=0)]) + 0.5 * np.abs(q_nn - q_gb)).astype(np.float32)
            q_ens = (0.50 * q_nn + 0.50 * q_gb).astype(np.float32)
            cvar = (0.50 * cvar_nn + 0.50 * np.column_stack([lgb_cvar.predict(X_sub), lgb_cvar.predict(X_sf)])).astype(np.float32) if lgb_cvar is not None else cvar_nn
            mfe = (0.50 * mfe_nn + 0.50 * np.column_stack([lgb_mfe.predict(X_sub), lgb_mfe.predict(X_sf)])).astype(np.float32) if lgb_mfe is not None else mfe_nn
            agree = (np.where(q_nn[:, 0] > q_nn[:, 1], 1, -1) == np.where(q_mid[:, 0] > q_mid[:, 1], 1, -1))
            out[sym] = {"q": q_ens, "cvar": cvar, "mfe": mfe, "clean": clean_p, "std": q_std, "agree": agree, "probs_full": probs_full}
    return out


def _compute_util(sc, lk: int, unc_pen: float, cvar_pen: float, mfe_w: float, clean_w: float = 0.08) -> tuple[float, float]:
    qb = float(sc["q"][lk, 0]) - unc_pen * float(sc["std"][lk, 0]) - cvar_pen * max(0.0, -float(sc["cvar"][lk, 0]) - 0.55) + mfe_w * (float(sc["mfe"][lk, 0]) - 1.2) + clean_w * (float(sc["clean"][lk, 0]) - 0.35)
    qs = float(sc["q"][lk, 1]) - unc_pen * float(sc["std"][lk, 1]) - cvar_pen * max(0.0, -float(sc["cvar"][lk, 1]) - 0.55) + mfe_w * (float(sc["mfe"][lk, 1]) - 1.2) + clean_w * (float(sc["clean"][lk, 1]) - 0.35)
    return qb, qs


def _eval_stream_ranked(panels, stream_scores, idxs_by_sym, rank_thr, min_abs_u, max_2x_spr_r, unc_pen, cvar_pen, mfe_w, require_loop_agree, use_session_gate, use_cluster_cap, exit_net, exit_cfg, sym_hurdles=None, span_years=1.0, pre_events=None):
    events = pre_events if pre_events is not None else sorted([(int(panels[sym]["ts"][br]), sym, int(br), lk) for sym, idxs in idxs_by_sym.items() for lk, br in enumerate(idxs)], key=lambda e: e[0])
    rank_gate = CausalRollingRankGate(window=1200) if rank_thr > 0.0 else None
    open_until: dict[str, int] = {}
    r1_l, r2_l, yr_l, ts_l, sym_l, sess_l = [], [], [], [], [], []
    for ts_now, sym, bar_rel, lk in events:
        d = panels[sym]; sc = stream_scores[sym]
        if use_session_gate:
            if not _is_liquid_session(sym, ts_now): continue
            if float(d["spr2x_r"][bar_rel]) > max_2x_spr_r or float(d["spr_spike"][bar_rel]) > 2.25: continue
        if require_loop_agree and not bool(sc["agree"][lk]): continue
        qb, qs = _compute_util(sc, lk, unc_pen, cvar_pen, mfe_w)
        best_u = max(qb, qs)
        q_rank = rank_gate.push_and_quantile(best_u) if rank_gate is not None else 1.0
        if ts_now < open_until.get(sym, -1): continue
        if use_cluster_cap:
            if sum(1 for t_ex in open_until.values() if t_ex > ts_now) >= 8: continue
            cl = CLUSTER_MAP.get(sym, "OTHER")
            if sum(1 for s_k, t_ex in open_until.items() if t_ex > ts_now and CLUSTER_MAP.get(s_k, "OTHER") == cl) >= 3: continue
        thr_sym = (min_abs_u + (sym_hurdles.get(sym, 0.0) if sym_hurdles else 0.0)) if min_abs_u > -100.0 else -999.0
        if q_rank < rank_thr or best_u < thr_sym: continue
        side = 1 if qb > qs + 0.02 else (-1 if qs > qb + 0.02 else 0)
        if side == 0: continue
        r1, r2, ex_ts = simulate_trade_dynamic(d, bar_rel, side, sc["probs_full"], exit_net, exit_cfg)
        open_until[sym] = ex_ts; r1_l.append(r1); r2_l.append(r2); yr_l.append(time.gmtime(ts_now).tm_year); ts_l.append(ts_now); sym_l.append(sym)
        hr = (ts_now // 3600) % 24; sess_l.append(3 if (hr >= 21 or hr < 1) else (0 if hr < 7 else (1 if hr < 13 else 2)))
    return score_trades(np.array(r1_l, dtype=np.float64), np.array(r2_l, dtype=np.float64), np.array(yr_l, dtype=np.int32), np.array(ts_l, dtype=np.int64), span_years=span_years, syms=sym_l, sessions=sess_l)


def calibrate_on_year(panels, cal_scores, cal_idxs, exit_net, target_min_t: int, target_max_t: int, is_student: bool = False):
    """Un-choked strictly purged calibration on `yr - 1` ONLY: searches BOTH direct causal quantiles (NO hardcoded
    0.00 floor!) AND pure causal rolling rank, plus optional cluster cap & Rust-exact exit presets."""
    spr_grid = [0.16, 0.22]
    risk_grid = [(0.0, 0.0, 0.0), (0.12 if not is_student else 0.0, 0.08, 0.03)]
    exit_presets = [
        ExitPolicyCfg(min_bars_before_exit=3, flip_prob=0.56, flip_gap=0.18, cut_val_thresh=-0.22, profit_val_thresh=-0.30, min_lock_r=1.35, be_trigger_r=1.15, partial_trigger_r=0.0, partial_close_frac=0.0, trail_start_r=1.65, trail_dist_r=0.75, runner_trigger_r=1.70, runner_prob=0.38, runner_tp_r=3.50),
        ExitPolicyCfg(min_bars_before_exit=3, flip_prob=0.58, flip_gap=0.20, cut_val_thresh=-0.24, profit_val_thresh=-0.32, min_lock_r=1.30, be_trigger_r=1.15, partial_trigger_r=1.65, partial_close_frac=0.30, trail_start_r=1.70, trail_dist_r=0.75, runner_trigger_r=1.75, runner_prob=0.38, runner_tp_r=3.50),
        ExitPolicyCfg(min_bars_before_exit=4, flip_prob=0.62, flip_gap=0.22, cut_val_thresh=-0.28, profit_val_thresh=-0.35, min_lock_r=1.45, be_trigger_r=1.25, partial_trigger_r=0.0, partial_close_frac=0.0, trail_start_r=1.80, trail_dist_r=0.80, runner_trigger_r=1.80, runner_prob=0.36, runner_tp_r=3.60),
        ExitPolicyCfg(min_bars_before_exit=4, flip_prob=0.99, flip_gap=0.99, cut_val_thresh=-2.50, profit_val_thresh=-2.50, min_lock_r=9.90, be_trigger_r=1.30, partial_trigger_r=0.0, partial_close_frac=0.0, trail_start_r=1.85, trail_dist_r=0.80, runner_trigger_r=1.75, runner_prob=0.36, runner_tp_r=3.50),
    ]
    max_s = max(spr_grid); cand_events = []
    for sym, idxs in cal_idxs.items():
        d = panels[sym]; sc = cal_scores[sym]; ts_arr = d["ts"]; spr_arr = d["spr2x_r"]; spk_arr = d["spr_spike"]; ag_arr = sc["agree"]
        for lk, br in enumerate(idxs):
            bri = int(br); t_v = int(ts_arr[bri])
            if not _is_liquid_session(sym, t_v): continue
            if float(spr_arr[bri]) > max_s or float(spk_arr[bri]) > 2.25: continue
            if (not is_student) and (not bool(ag_arr[lk])): continue
            cand_events.append((t_v, sym, bri, lk))
    cand_events.sort(key=lambda e: e[0])

    top_entries, fallback_entries = [], []
    for unc_p, cvar_p, mfe_w in risk_grid:
        u_vals = []
        for _, sym, _, lk in cand_events:
            qb0, qs0 = _compute_util(cal_scores[sym], lk, unc_p, cvar_p, mfe_w)
            if abs(qb0 - qs0) > 0.02: u_vals.append(max(qb0, qs0))
        u_arr = np.array(u_vals, dtype=np.float64) if u_vals else np.array([-0.04, 0.0, 0.04])
        abs_grid = sorted(set(round(float(v), 4) for v in np.quantile(u_arr, [0.45, 0.58, 0.68, 0.76, 0.84, 0.90, 0.94, 0.97])))
        gate_cands = [(0.0, u_t) for u_t in abs_grid] + [(r_t, -999.0) for r_t in (0.72, 0.80, 0.86, 0.91, 0.95, 0.975)]
        for r_thr, min_u in gate_cands:
            for max_spr in spr_grid:
                for use_cc in (False, True):
                    m = _eval_stream_ranked(panels, cal_scores, cal_idxs, r_thr, min_u, max_spr, unc_p, cvar_p, mfe_w, not is_student, True, use_cc, exit_net, exit_presets[0], None, 1.0, cand_events)
                    tr = m["trades"]; in_band = (target_min_t <= tr <= target_max_t)
                    band_pen = 0.0 if in_band else -abs(tr - (target_min_t if tr < target_min_t else target_max_t)) * 0.12
                    obj = m["net_r_2x"] * (1.25 if (m["avg_rr_2x"] or 1.0) >= 1.60 else 0.80) - 0.18 * m["max_dd_2x_r"] + band_pen
                    item = (obj, r_thr, min_u, max_spr, unc_p, cvar_p, mfe_w, not is_student, use_cc)
                    fallback_entries.append(item)
                    if tr >= max(30, int(target_min_t * 0.45)): top_entries.append(item)

    ranked = top_entries if top_entries else fallback_entries; ranked.sort(key=lambda x: x[0], reverse=True)
    best_score = -1e18; best_cfg = (0.0, -0.02, 0.18, 0.0, 0.0, 0.0, not is_student, False, exit_presets[0], {})
    for _, r_thr, min_u, max_spr, unc_p, cvar_p, mfe_w, req_ag, use_cc in ranked[:3]:
        for ex_cfg in exit_presets:
            m = _eval_stream_ranked(panels, cal_scores, cal_idxs, r_thr, min_u, max_spr, unc_p, cvar_p, mfe_w, req_ag, True, use_cc, exit_net, ex_cfg, None, 1.0, cand_events)
            tr = m["trades"]; in_band = (target_min_t <= tr <= target_max_t)
            band_pen = 0.0 if in_band else -abs(tr - (target_min_t if tr < target_min_t else target_max_t)) * 0.12
            obj = m["net_r_2x"] * (1.25 if (m["avg_rr_2x"] or 1.0) >= 1.60 else 0.80) - 0.18 * m["max_dd_2x_r"] + band_pen
            if obj > best_score:
                best_score = obj
                eb_hurdles = {sk: round(min(0.06, -eb_mu * 0.45), 4) for sk, sv in m["by_symbol_2x"].items() if (eb_mu := float(sv["net_r_2x"]) / (int(sv["trades"]) + 25.0)) < -0.025}
                best_cfg = (r_thr, min_u, max_spr, unc_p, cvar_p, mfe_w, req_ag, use_cc, ex_cfg, eb_hurdles)
    return best_cfg


def run_wave11() -> None:
    t0 = time.time()
    probe = NexusV12MegaMtfFalconMoE()
    t_tot, t_act = probe.param_summary()
    del probe
    print(f"=== Wave 11 XL: {t_tot/1e6:.1f}M-Total / {t_act/1e6:.1f}M-Active 4-Timeframe (M15+H1+H4+D1/W1-30yr) Mega-Falcon-MoE on {DEVICE} (GPUs={N_GPUS}, BF16={USE_BF16_CUDA}, XLA={USE_XLA}, CPUs={os.cpu_count()}, LGB={HAS_LGB}) ===", flush=True)
    run_causality_gate()
    panels = load_wave11_markets()
    if not panels: raise RuntimeError("No market panels loaded!")

    years_eval = [2021, 2022, 2023, 2024, 2025, 2026]
    tiers = {"hft_active": (600, 1400), "active_swing": (180, 440), "selective_alpha": (60, 160)}
    teacher_stream_by_yr, student_stream_by_yr = {}, {}
    final_prod_artifacts = None

    for test_yr in years_eval:
        ft0 = time.time()
        ts_cal_start = int(dt.datetime(test_yr - 1, 1, 1, tzinfo=dt.timezone.utc).timestamp())
        ts_test_start = int(dt.datetime(test_yr, 1, 1, tzinfo=dt.timezone.utc).timestamp())
        ts_test_end = int(dt.datetime(test_yr + 1, 1, 1, tzinfo=dt.timezone.utc).timestamp())

        teacher, gbdt_bundle, student, exit_net, probs_full_by_sym = fit_fold_models(panels, ts_cal_start, seed=111100 + test_yr)
        cal_idxs = {s: v for s, v in ((sym, np.flatnonzero((d["ts"] >= ts_cal_start) & (d["ts_exit"] < ts_test_start))) for sym, d in panels.items()) if len(v) > 0}
        test_idxs = {s: v for s, v in ((sym, np.flatnonzero((d["ts"] >= ts_test_start) & (d["ts"] < ts_test_end))) for sym, d in panels.items()) if len(v) > 0}

        cal_t = score_subset(panels, cal_idxs, teacher, gbdt_bundle, student, probs_full_by_sym, use_student_only=False)
        test_t = score_subset(panels, test_idxs, teacher, gbdt_bundle, student, probs_full_by_sym, use_student_only=False)
        cal_s = score_subset(panels, cal_idxs, teacher, gbdt_bundle, student, probs_full_by_sym, use_student_only=True)
        test_s = score_subset(panels, test_idxs, teacher, gbdt_bundle, student, probs_full_by_sym, use_student_only=True)

        t_cfgs = {tn: calibrate_on_year(panels, cal_t, cal_idxs, exit_net, tmin, tmax, False) for tn, (tmin, tmax) in tiers.items()}
        s_cfgs = {tn: calibrate_on_year(panels, cal_s, cal_idxs, exit_net, tmin, tmax, True) for tn, (tmin, tmax) in tiers.items()}
        teacher_stream_by_yr[test_yr] = (test_t, test_idxs, exit_net, t_cfgs)
        student_stream_by_yr[test_yr] = (test_s, test_idxs, exit_net, s_cfgs)

        for tname in ("hft_active", "active_swing"):
            rt, mu, ms, up, cp, mw, ra, ucc, exc, ebh = t_cfgs[tname]
            mt = _eval_stream_ranked(panels, test_t, test_idxs, rt, mu, ms, up, cp, mw, ra, True, ucc, exit_net, exc, ebh, 1.0)
            rts, mus, mss, ups, cps, mws, ras, uccs, excs, ebhs = s_cfgs[tname]
            ms_r = _eval_stream_ranked(panels, test_s, test_idxs, rts, mus, mss, ups, cps, mws, ras, True, uccs, exit_net, excs, ebhs, 1.0)
            print(f"  [FOLD {test_yr} {tname:12s}] Mega200M: {mt['net_r_2x']:+7.2f}R (1x={mt['net_r_1x']:+7.2f}R, {mt['trades']:4d}t, AvgRR={mt['avg_rr_2x']}) | EdgeXL2.5M: {ms_r['net_r_2x']:+7.2f}R ({ms_r['trades']:4d}t, AvgRR={ms_r['avg_rr_2x']}) | {time.time()-ft0:.1f}s", flush=True)

        if test_yr == 2026: final_prod_artifacts = (teacher, student, exit_net, s_cfgs)
        else: del teacher, student
        del gbdt_bundle; gc.collect()
        if torch.cuda.is_available(): torch.cuda.empty_cache()

    def _run_6yr_continuous(stream_by_yr: dict, tier_name: str, mode: str) -> dict[str, Any]:
        use_gate = mode != "static_ungated"
        use_exit = mode in ("dynamic_exit_v3", "wave11_full_dual_loop")
        use_learner = mode == "wave11_full_dual_loop"
        rank_gate = CausalRollingRankGate(window=1200)
        graph = LearnerMemoryGraphV2(); pending: list[LearnerEpisode] = []; open_until: dict[str, int] = {}
        r1_l, r2_l, yr_l, ts_l, sym_l, sess_l = [], [], [], [], [], []; last_dream = 0

        for yr in years_eval:
            if yr not in stream_by_yr: continue
            sc_map, idxs_map, exit_net, cfgs = stream_by_yr[yr]
            rank_thr, min_u, max_spr, unc_p, cvar_p, mfe_w, req_ag, use_cc, ex_cfg, eb_hurdles = cfgs[tier_name]
            use_cluster = use_exit and use_cc
            events = sorted([(int(panels[sym]["ts"][br]), sym, int(br), lk) for sym, idxs in idxs_map.items() for lk, br in enumerate(idxs)], key=lambda e: e[0])
            for ts_now, sym, bar_rel, lk in events:
                if use_learner and pending:
                    keep = []
                    for ep in pending:
                        if ep.exit_ts <= ts_now: graph.ingest_settled_trade(ep, ts_now)
                        else: keep.append(ep)
                    pending = keep
                    if ts_now - last_dream >= 86_400 and graph.episodes:
                        graph.dream(ts_now); last_dream = ts_now
                d = panels[sym]; sc = sc_map[sym]
                if use_gate:
                    if not _is_liquid_session(sym, ts_now): continue
                    if float(d["spr2x_r"][bar_rel]) > max_spr or float(d["spr_spike"][bar_rel]) > 2.25: continue
                if req_ag and not bool(sc["agree"][lk]): continue
                qb, qs = _compute_util(sc, lk, unc_p, cvar_p, mfe_w)
                x72 = d["X"][bar_rel]; hr = (ts_now // 3600) % 24
                sess = 3 if (hr >= 21 or hr < 1) else (0 if hr < 7 else (1 if hr < 13 else 2))
                vol_b = 0 if x72[13] < -0.25 else (1 if x72[13] < 0.15 else (2 if x72[13] < 0.45 else 3))
                fp8 = x72[[0, 2, 7, 8, 11, 13, 14, 16]].astype(np.float32)
                if use_learner:
                    qb, qs = dory_learner_veto_adjust(qb, qs, graph.retrieve_context(sym, sess, vol_b, fp8, ts_now))
                best_u = max(qb, qs)
                q_rank = rank_gate.push_and_quantile(best_u) if rank_thr > 0.0 else 1.0
                if ts_now < open_until.get(sym, -1): continue
                if use_cluster:
                    if sum(1 for t_ex in open_until.values() if t_ex > ts_now) >= 8: continue
                    cl = CLUSTER_MAP.get(sym, "OTHER")
                    if sum(1 for s_k, t_ex in open_until.items() if t_ex > ts_now and CLUSTER_MAP.get(s_k, "OTHER") == cl) >= 3: continue
                eff_rank_thr = min(0.995, rank_thr + (graph.causal_rank_boost() if (use_learner and rank_thr > 0.0) else 0.0))
                thr_sym = (min_u + (eb_hurdles.get(sym, 0.0) if use_exit else 0.0)) if min_u > -100.0 else -999.0
                if q_rank < eff_rank_thr or best_u < thr_sym: continue
                side = 1 if qb > qs + 0.02 else (-1 if qs > qb + 0.02 else 0)
                if side == 0: continue
                r1, r2, ex_ts = simulate_trade_dynamic(d, bar_rel, side, sc["probs_full"], exit_net if use_exit else None, ex_cfg if use_exit else None)
                open_until[sym] = ex_ts; r1_l.append(r1); r2_l.append(r2); yr_l.append(time.gmtime(ts_now).tm_year); ts_l.append(ts_now); sym_l.append(sym); sess_l.append(sess)
                if use_learner: pending.append(LearnerEpisode(sym, sess, vol_b, side, r2, max(0.0, r1 - r2), ex_ts, fp8))
        span_yrs = max(1.0, (max(ts_l) - min(ts_l)) / (365.25 * 86400.0)) if len(ts_l) >= 2 else 6.0
        return score_trades(np.array(r1_l, dtype=np.float64), np.array(r2_l, dtype=np.float64), np.array(yr_l, dtype=np.int32), np.array(ts_l, dtype=np.int64), span_years=span_yrs, syms=sym_l, sessions=sess_l)

    teacher_res, student_res = {}, {}
    print("\n=== WAVE 11 XL 4-TIMEFRAME MEGA-FALCON-MOE STRICT 6-YEAR UNSEEN WALK-FORWARD RESULTS (2021-2026) ===", flush=True)
    for tname in tiers:
        teacher_res[tname] = {}; student_res[tname] = {}
        for mode in ("static_ungated", "static_gated", "dynamic_exit_v3", "wave11_full_dual_loop"):
            rt = _run_6yr_continuous(teacher_stream_by_yr, tname, mode)
            rs = _run_6yr_continuous(student_stream_by_yr, tname, mode)
            teacher_res[tname][mode] = rt; student_res[tname][mode] = rs
            print(f"  [MEGA200M   {tname:15s} | {mode:21s}] 1x={rt['net_r_1x']:+8.2f}R | 2x={rt['net_r_2x']:+8.2f}R | {rt['trades']:5d}t ({rt['trades_per_year']:6.1f}/yr) | AvgRR={rt['avg_rr_2x']} | E[R]={rt['avg_r_per_trade_2x']:+.4f} | MaxDD={rt['max_dd_2x_r']:6.2f}R | Sh={rt['sharpe_daily_2x']:+.2f} | Yrs={rt['pos_years_2x']}/6", flush=True)
            if mode in ("dynamic_exit_v3", "wave11_full_dual_loop"):
                print(f"  [EDGEXL2.5M {tname:15s} | {mode:21s}] 1x={rs['net_r_1x']:+8.2f}R | 2x={rs['net_r_2x']:+8.2f}R | {rs['trades']:5d}t ({rs['trades_per_year']:6.1f}/yr) | AvgRR={rs['avg_rr_2x']} | E[R]={rs['avg_r_per_trade_2x']:+.4f} | MaxDD={rs['max_dd_2x_r']:6.2f}R | Sh={rs['sharpe_daily_2x']:+.2f} | Yrs={rs['pos_years_2x']}/6", flush=True)

    export_info = {}
    if final_prod_artifacts is not None:
        prod_teacher, prod_student, prod_exit_net, prod_cfgs = final_prod_artifacts
        op_json = {
            tn: {
                "edge_thr": round(float(prod_cfgs[tn][1]), 4), "rolling_rank_thr": round(float(prod_cfgs[tn][0]), 4),
                "max_2x_spr_r": round(float(prod_cfgs[tn][2]), 4), "cvar_pen": round(float(prod_cfgs[tn][4]), 4),
                "mfe_w": round(float(prod_cfgs[tn][5]), 4), "max_spread_spike": 2.25, "market_eb_hurdles": prod_cfgs[tn][9],
            } for tn in prod_cfgs
        }
        export_info = export_wave11_artifacts(prod_teacher, prod_student, prod_exit_net, prod_cfgs["hft_active"][8], op_json, {
            "hft_active_edgexl_2x": student_res["hft_active"]["wave11_full_dual_loop"],
            "active_swing_edgexl_2x": student_res["active_swing"]["wave11_full_dual_loop"],
            "hft_active_mega200m_2x": teacher_res["hft_active"]["wave11_full_dual_loop"],
        })
        print(f"\nExported Wave 11 XL Mega-MTF-Falcon-MoE + Model-Souped Pure-Rust EdgeXL (2.47M): {export_info}", flush=True)

    report = {
        "wave": f"Wave 11 XL — {t_tot/1e6:.1f}M-Total / {t_act/1e6:.1f}M-Active 4-Timeframe (M15+H1+H4+D1/W1-30yr) Mega-Falcon-MoE + Multi-Family GBDT + Model-Souped 2.47M EdgeXL",
        "built_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "device": str(DEVICE), "elapsed_s": round(time.time() - t0, 1),
        "markets": sorted(panels.keys()),
        "teacher_total_params": t_tot, "teacher_active_params": t_act,
        "teacher_mega200m_ensemble": teacher_res, "rust_edge_xl_2m5": student_res, "exported_artifacts": export_info,
    }
    rep_path = OUT_DIR / "wave11_mega_mtf_falcon_moe_xl_report.json"
    rep_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"Saved Wave 11 XL report -> {rep_path} (total elapsed={report['elapsed_s']}s)", flush=True)


if __name__ == "__main__":
    run_wave11()
