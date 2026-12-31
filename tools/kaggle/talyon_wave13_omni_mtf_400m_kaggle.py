#!/usr/bin/env python3
"""Wave 13 Frontier Flagship — `Talyon-Nexus-V13-OmniMTF-380M` (Built for Kaggle TPU v5e-8 128GB HBM & GPU T4x2!)

The BIGGEST & BADDEST end-to-end raw multi-timeframe trading foundation model that fits & trains cleanly on Kaggle:
  1. ALL 6 Canonical Tick-Rebuilt Timeframes (`M5 + M15 + H1 + H4 + D1 + W1`) from 7.74 BILLION real millisecond ticks
     (`jordanuptonph/talyon-tick-6tf-data`, 12.07M bars across 17 markets, 2009-2026) + 30-Year Daily Global Macro
     (`jordanuptonph/talyon-xl-dual-tf-data/daily_45markets.npz`):
       - Stream 1 `M5` ( 96 bars x 12 raw ch =  8h intrabar tape) -> 4L Gated Causal Hyena + Falcon-2/3 (T=12)
       - Stream 2 `M15`( 64 bars x 12 raw ch = 16h intrabar tape) -> 4L Gated Causal Hyena + Falcon-2/3 (T=16)
       - Stream 3 `H1` ( 96 bars x 14 raw ch =  4d execution tape)-> 5L Gated Causal Hyena + Falcon-2/3 (T=16)
       - Stream 4 `H4` ( 64 bars x 12 raw ch = 11d swing tape)    -> 3L Causal RoPE Transformer + Falcon-2/3 (T=16)
       - Stream 5 `D1` ( 96 bars x 14 raw ch = 4.5mo structure)   -> 3L Causal RoPE Transformer
       - Stream 6 `W1` ( 52 bars x 12 raw ch =  1yr macro chart)  -> 2L Causal RoPE Transformer
       - Stream 7 Standard Session / Execution-Cost / Asset / Peer / Macro Context (ZERO fake strategy heuristics!)
         + Wave 8c proven 58-feature residual context -> 72D summary for distillation into 2.47M Pure-Rust EdgeXL!
  2. Massive Cross-Timeframe Multi-Timeframe Confirmation Fusion Backbone (~380M Total / ~255M Active Params!):
       - 6-Layer `d=1280` (16 heads) Cross-Timeframe Sparse SwiGLU MoE Transformer (2 Shared + 8 Routed Experts, Top-4 Active)
         operating over 47 tokens (`[CLS] + 6 M5 + 6 M15 + 8 H1 + 6 H4 + 6 D1 + 4 W1 + 10 Session/Context/Macro tokens`)
       - Explicit Timeframe-ID Embeddings + Full Cross-Timeframe Attention so the AI discovers its OWN multi-timeframe
         confirmation patterns, liquidity sweeps, session-open traps, and trend continuations directly from raw tape!
       - Deep SwiGLU-Dory K=6 Iterative Reasoning Head (`d=1024`) with QR-DQN 5-Quantiles + MFE/MAE + Calibrated Logits!
  3. ZERO Faking & Strict Scientific Integrity:
       - Gate 1: Automated 0.00e+00 7-Stream Future-Mutation Causality Gate (M5/M15/H1/H4/D1/W1 + Macro)
       - Gate 2: Automated < 1e-4 7-Stream Exact Price-Inversion Sign-Mask Symmetry Gate across ALL 6 timeframes!
       - Strict purged yearly walk-forward (`train: ts_exit < yr - 1`, `cal: yr - 1`, `test: yr`)
       - Exact 1x & 2x real millisecond spreads + exact millisecond `hl_order` intra-bar SL/TP path resolution!
       - Purged chronological 88%/12% internal-val early stopping (72h purge) + val-optimal adaptive neural-GBDT `w_nn`
       - Wave 8c exact Rust-parity `DoryExitCritic v2.2` + `Learner-1` + Model-Souped 2.47M Pure-Rust `NexusV11EdgeXL`!
"""
from __future__ import annotations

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
from torch.utils.checkpoint import checkpoint as grad_ckpt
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
            print(f"  [Info] XLA unavailable, running on CPU ({os.cpu_count()} cores): {_xla_err}", flush=True)


def _xla_sync() -> None:
    if USE_XLA and _XLA_SYNC is not None:
        _XLA_SYNC()


def _autocast_ctx():
    if USE_AMP:
        return torch.amp.autocast("cuda", dtype=(torch.bfloat16 if USE_BF16_CUDA else torch.float16), enabled=True)
    if USE_XLA:
        return torch.amp.autocast("xla", dtype=torch.bfloat16, enabled=True)
    return torch.amp.autocast("cpu", enabled=False)


_env_out = os.environ.get("WAVE13_OUT_DIR", "").strip()
if _env_out:
    OUT_DIR = pathlib.Path(_env_out)
    OUT_DIR.mkdir(parents=True, exist_ok=True)
else:
    OUT_DIR = pathlib.Path("/kaggle/working")
    if str(OUT_DIR).startswith("/kaggle") and pathlib.Path("/kaggle").exists():
        OUT_DIR.mkdir(parents=True, exist_ok=True)
    else:
        OUT_DIR = pathlib.Path("build/wave13_local")
        OUT_DIR.mkdir(parents=True, exist_ok=True)

FEAT_DIM = 72
SESS_DIM = 16
EXIT_FEAT_DIM = 12
N_QUANTILES = 5
QUANTILE_TAUS = (0.10, 0.25, 0.50, 0.75, 0.90)

# Raw 6-Timeframe sequence lengths & channel widths (all strictly closed-bar aligned!)
M5_LEN, M5_CH = 96, 12
M15_LEN, M15_CH = 64, 12
H1_LEN, H1_CH = 96, 14
H4_LEN, H4_CH = 64, 12
D1_LEN, D1_CH = 96, 14
W1_LEN, W1_CH = 52, 12

TF_SEC = {"m5": 300, "m15": 900, "h1": 3600, "h4": 14_400, "d1": 86_400, "w1": 604_800}

SL_MULT = 1.60
TP_MULT = 3.20
HORIZON_BARS = 36

CRYPTO_SYMS = {"BTCUSD", "ETHUSD", "SOLUSD", "XRPUSD"}
FX_MAJOR_SYMS = {"EURUSD", "GBPUSD", "AUDUSD", "NZDUSD", "USDCHF", "USDCAD", "USDJPY", "EURGBP"}
JPY_CROSS_SYMS = {"USDJPY", "EURJPY", "GBPJPY", "AUDJPY"}
INDEX_SYMS = {"SPX500", "NAS100", "GER40", "US30", "UK100", "JPN225"}
METAL_OIL_SYMS = {"XAUUSD", "XAGUSD", "USOIL"}

PEER_MAP: dict[str, tuple[str, float, str, float]] = {
    "EURUSD": ("GBPUSD", 1.0, "USDJPY", -1.0), "GBPUSD": ("EURUSD", 1.0, "USDJPY", -1.0),
    "AUDUSD": ("NZDUSD", 1.0, "SPX500", 1.0),  "NZDUSD": ("AUDUSD", 1.0, "SPX500", 1.0),
    "USDJPY": ("EURJPY", 1.0, "EURUSD", -1.0), "USDCHF": ("EURUSD", -1.0, "USDJPY", 1.0),
    "USDCAD": ("USOIL", -1.0, "EURUSD", -1.0), "EURJPY": ("USDJPY", 1.0, "EURUSD", 1.0),
    "GBPJPY": ("USDJPY", 1.0, "GBPUSD", 1.0),  "AUDJPY": ("AUDUSD", 1.0, "USDJPY", 1.0),
    "EURGBP": ("EURUSD", 1.0, "GBPUSD", -1.0), "XAUUSD": ("XAGUSD", 1.0, "USDJPY", -1.0),
    "XAGUSD": ("XAUUSD", 1.0, "USDJPY", -1.0), "USOIL":  ("SPX500", 1.0, "USDCAD", -1.0),
    "SPX500": ("NAS100", 1.0, "US30", 1.0),    "NAS100": ("SPX500", 1.0, "GER40", 1.0),
    "US30":   ("SPX500", 1.0, "GER40", 1.0),   "GER40":  ("SPX500", 1.0, "UK100", 1.0),
    "UK100":  ("GER40", 1.0, "SPX500", 1.0),   "JPN225": ("SPX500", 1.0, "USDJPY", 1.0),
    "BTCUSD": ("ETHUSD", 1.0, "NAS100", 1.0),  "ETHUSD": ("BTCUSD", 1.0, "SOLUSD", 1.0),
    "SOLUSD": ("ETHUSD", 1.0, "BTCUSD", 1.0),  "XRPUSD": ("BTCUSD", 1.0, "ETHUSD", 1.0),
}

# Exact mathematically verified sign-equivariance masks (ALL verified by Gate 2 before training!):
# Raw 12-ch TF stream: [ret_1(-1), body(-1), wick_diff(-1), wick_tot(+1), log_rng(+1), log_tk(+1),
#                       ofi_cvd(-1), spr_norm(+1), vwap_dev(-1), hl_order(-1), sin_hr(+1), cos_hr(+1)]
RAW_SIGN_12 = np.array([-1, -1, -1, 1, 1, 1, -1, 1, -1, -1, 1, 1], dtype=np.float32)
RAW_SIGN_14 = np.array([-1, -1, -1, 1, 1, 1, -1, 1, -1, -1, 1, 1, 1, 1], dtype=np.float32)
# Standard 16-d Session/Market/Cost context: ALL unsigned (+1) standard market metadata!
SESS_SIGN_16 = np.ones(SESS_DIM, dtype=np.float32)

# Exact Wave 8c + 14 additive feature sign mask (verified 6.59e-14 in Wave 12!)
SIGN_MASK_72 = np.array(
    [-1] * 12 + [1] * 8
    + [-1, -1, -1, -1, -1, 1, -1, -1]
    + [-1, -1, -1, -1, -1, 1, -1, -1]
    + [-1, -1, 1, 1, 1, 1]
    + [-1, -1, -1, -1, 1, 1]
    + [-1, -1, -1, -1, -1, -1, -1, -1, 1, 1]
    + [1] * 8
    + [1, 1, -1, -1]
    + [1, 1],
    dtype=np.float32,
)
assert len(SIGN_MASK_72) == FEAT_DIM

FEAT_GROUPS: list[tuple[int, int]] = [
    (0, 12), (12, 20), (20, 28), (28, 36), (36, 42),
    (42, 48), (48, 58), (58, 66), (66, 72),
]


# ------------------------------------------------------------------ 1. Pure Raw 6-TF Stream Builder + Strictly Causal Alignment

def _ema_causal(x: np.ndarray, span: int) -> np.ndarray:
    n = len(x); out = np.empty(n, dtype=np.float64); out[0] = x[0]; a = 2.0 / (span + 1.0)
    for i in range(1, n): out[i] = a * x[i] + (1.0 - a) * out[i - 1]
    return out


def _roll_mean(x: np.ndarray, w: int) -> np.ndarray:
    cs = np.concatenate(([0.0], np.cumsum(x, dtype=np.float64)))
    idx = np.arange(len(x)); lo = np.maximum(0, idx - w + 1)
    return (cs[idx + 1] - cs[lo]) / (idx - lo + 1)


def _roll_std(x: np.ndarray, w: int) -> np.ndarray:
    m = _roll_mean(x, w); m2 = _roll_mean(x * x, w)
    return np.sqrt(np.maximum(m2 - m * m, 1e-12))


def _rolling_atr(h: np.ndarray, l: np.ndarray, c: np.ndarray, win: int = 14) -> np.ndarray:
    prev_c = np.r_[c[0], c[:-1]]
    tr = np.maximum(h - l, np.maximum(np.abs(h - prev_c), np.abs(l - prev_c)))
    csum = np.cumsum(np.r_[0.0, tr]); idx = np.arange(len(c)); s0 = np.maximum(0, idx - win + 1)
    return np.maximum((csum[idx + 1] - csum[s0]) / np.maximum(idx - s0 + 1, 1), 1e-9)


def fracdiff_weights(d: float = 0.40, window: int = 20) -> np.ndarray:
    w = np.empty(window, dtype=np.float64); w[0] = 1.0
    for k in range(1, window): w[k] = -w[k - 1] * (d - (k - 1)) / k
    return w


def levy_area_rolling(dx: np.ndarray, dy: np.ndarray, w: int = 8) -> np.ndarray:
    n = len(dx); out = np.zeros(n, dtype=np.float64)
    if n <= w: return out
    dx = np.ascontiguousarray(dx, dtype=np.float64); dy = np.ascontiguousarray(dy, dtype=np.float64)
    s0 = dx.strides[0]
    WX = np.lib.stride_tricks.as_strided(dx, shape=(n - w + 1, w), strides=(s0, s0))
    WY = np.lib.stride_tricks.as_strided(dy, shape=(n - w + 1, w), strides=(s0, s0))
    CX = np.cumsum(WX, axis=1) - WX; CY = np.cumsum(WY, axis=1) - WY
    area = 0.5 * np.sum(CX * WY - CY * WX, axis=1)
    denom = np.sqrt(np.sum(WX * WX, axis=1) * np.sum(WY * WY, axis=1)) + 1e-9
    out[w - 1 :] = np.clip(area / denom, -4.0, 4.0)
    return out


def build_raw_tf_stream(tf_dict: dict[str, np.ndarray] | None, extra_mode: str = "none") -> tuple[np.ndarray, np.ndarray]:
    """Convert any raw tick-rebuilt timeframe OHLC+Micro dict into a pure, minimal-assumption,
    scale-invariant, price-inversion-symmetric tensor `(N, 12 or 14)` + close timestamps `ts_close`.
    """
    ch = 14 if extra_mode in ("h1", "d1") else 12
    if tf_dict is None or len(tf_dict.get("ts", [])) < 5:
        return np.zeros((1,), dtype=np.int64), np.zeros((1, ch), dtype=np.float32)

    ts = np.asarray(tf_dict["ts"], dtype=np.int64)
    o = np.asarray(tf_dict["o"], dtype=np.float64); h = np.asarray(tf_dict["h"], dtype=np.float64)
    l = np.asarray(tf_dict["l"], dtype=np.float64); c = np.asarray(tf_dict["c"], dtype=np.float64)
    n = len(c)
    tk = np.maximum(np.asarray(tf_dict["tick_count"], dtype=np.float64), 1.0) if "tick_count" in tf_dict else np.ones(n)
    spr = np.maximum(np.asarray(tf_dict["median_spread"], dtype=np.float64), 0.0) if "median_spread" in tf_dict else np.zeros(n)
    cvd = np.asarray(tf_dict["tick_cvd"], dtype=np.float64) if "tick_cvd" in tf_dict else np.zeros(n)
    vwap = np.clip(np.asarray(tf_dict["vwap_dev"], dtype=np.float64), -3.0, 3.0) if "vwap_dev" in tf_dict else np.zeros(n)
    hlo = np.asarray(tf_dict["hl_order"], dtype=np.float64) if "hl_order" in tf_dict else np.zeros(n)

    atr = _rolling_atr(h, l, c, 14)
    prev_c = np.r_[c[0], c[:-1]]
    ret_1 = np.clip((c - prev_c) / atr, -5.0, 5.0)
    body = np.clip((c - o) / atr, -4.0, 4.0)
    uw = np.maximum(h - np.maximum(o, c), 0.0); lw = np.maximum(np.minimum(o, c) - l, 0.0)
    wick_diff = np.clip((lw - uw) / atr, -4.0, 4.0)
    wick_tot = np.clip((uw + lw) / atr, 0.0, 5.0)
    log_rng = np.clip(np.log(np.maximum((h - l) / atr, 0.05)), -3.0, 3.0)
    ltk = np.log1p(tk); log_tk = np.clip(ltk - _ema_causal(ltk, 24), -4.0, 4.0)
    ofi_cvd = np.clip((cvd / tk) * 3.0, -3.0, 3.0)
    spr_norm = np.clip(spr / atr, 0.0, 2.0)

    sec_day = (ts % 86400).astype(np.float64) / 86400.0 * (2.0 * math.pi)
    sin_hr, cos_hr = np.sin(sec_day), np.cos(sec_day)

    cols = [ret_1, body, wick_diff, wick_tot, log_rng, log_tk, ofi_cvd, spr_norm, vwap, hlo, sin_hr, cos_hr]
    if extra_mode == "h1":
        if "p95_spread" in tf_dict:
            p95 = np.maximum(np.asarray(tf_dict["p95_spread"], dtype=np.float64), spr)
            f_p95 = np.clip(np.log(np.maximum(p95 / np.maximum(spr, 1e-9), 1.0)), 0.0, 3.0)
        else:
            f_p95 = np.zeros(n)
        if "tick_rv" in tf_dict:
            rv = np.maximum(np.asarray(tf_dict["tick_rv"], dtype=np.float64), 0.0)
            f_rv = np.clip(np.log(np.maximum(rv / np.maximum(atr / np.maximum(c, 1e-9), 1e-9), 0.05)), -3.0, 3.0)
        else:
            f_rv = np.zeros(n)
        cols.extend([f_p95, f_rv])
    elif extra_mode == "d1":
        dow = ((ts // 86400 + 4) % 7).astype(np.float64) / 7.0 * (2.0 * math.pi)
        cols.extend([np.sin(dow), np.cos(dow)])

    mat = np.nan_to_num(np.column_stack(cols), nan=0.0, posinf=0.0, neginf=0.0).astype(np.float32)
    return ts, mat


def _resample_from_h1(ts: np.ndarray, o: np.ndarray, h: np.ndarray, l: np.ndarray, c: np.ndarray, tk: np.ndarray, spr: np.ndarray, cvd: np.ndarray, bucket_sec: int) -> dict[str, np.ndarray]:
    """Fallback exact causal aggregator from H1 when native H4/D1/W1 NPZ is absent."""
    bkt = (ts // bucket_sec) * bucket_sec
    nb = np.r_[True, bkt[1:] != bkt[:-1]]
    starts = np.flatnonzero(nb); ends = np.r_[starts[1:], len(ts)]
    m = len(starts)
    out = {k: np.empty(m, dtype=(np.int64 if k == "ts" else np.float64)) for k in ("ts", "o", "h", "l", "c", "tick_count", "median_spread", "tick_cvd")}
    for i in range(m):
        s, e = int(starts[i]), int(ends[i])
        out["ts"][i] = int(bkt[s]); out["o"][i] = o[s]; out["h"][i] = np.max(h[s:e]); out["l"][i] = np.min(l[s:e]); out["c"][i] = c[e - 1]
        out["tick_count"][i] = np.sum(tk[s:e]); out["median_spread"][i] = np.median(spr[s:e]); out["tick_cvd"][i] = np.sum(cvd[s:e])
    return out


def _causal_htf_8(ts: np.ndarray, o: np.ndarray, h: np.ndarray, l: np.ndarray, c: np.ndarray, bucket_sec: int) -> np.ndarray:
    n = len(c); out = np.zeros((n, 8), dtype=np.float32); bkt = ts // bucket_sec
    htf_c, htf_h, htf_l, htf_tr = [], [], [], []
    cur_b = int(bkt[0]); cur_h = float(h[0]); cur_l = float(l[0]); cur_c = float(c[0])
    prev_c = cur_c; ema20 = cur_c; ema50 = cur_c; a20 = 2.0 / 21.0; a50 = 2.0 / 51.0
    for i in range(n):
        bi = int(bkt[i])
        if bi != cur_b:
            htf_c.append(cur_c); htf_h.append(cur_h); htf_l.append(cur_l)
            htf_tr.append(max(cur_h - cur_l, abs(cur_h - prev_c), abs(cur_l - prev_c)))
            ema20 = a20 * cur_c + (1.0 - a20) * ema20; ema50 = a50 * cur_c + (1.0 - a50) * ema50
            prev_c = cur_c; cur_b = bi; cur_h = float(h[i]); cur_l = float(l[i]); cur_c = float(c[i])
        else:
            if float(h[i]) > cur_h: cur_h = float(h[i])
            if float(l[i]) < cur_l: cur_l = float(l[i])
            cur_c = float(c[i])
        m = len(htf_c)
        if m < 2: continue
        atr_s = max(float(np.mean(htf_tr[-14:])), 1e-9); atr_l = max(float(np.mean(htf_tr[-40:])) if m >= 5 else atr_s, 1e-9)
        c1 = htf_c[-1]; c3 = htf_c[-3] if m >= 3 else htf_c[0]; c6 = htf_c[-6] if m >= 6 else htf_c[0]
        win_h = max(max(htf_h[-20:]), cur_h); win_l = min(min(htf_l[-20:]), cur_l)
        out[i] = (
            float(np.clip((cur_c - c1) / atr_s, -5.0, 5.0)),
            float(np.clip((cur_c - c3) / (atr_s * math.sqrt(3.0)), -5.0, 5.0)),
            float(np.clip((cur_c - c6) / (atr_s * math.sqrt(6.0)), -5.0, 5.0)),
            float(np.clip((cur_c - ema20) / (atr_s * 2.5), -5.0, 5.0)),
            float(np.clip(2.0 * (cur_c - win_l) / max(win_h - win_l, 1e-9) - 1.0, -1.0, 1.0)),
            float(np.clip(math.log(atr_s / atr_l), -2.5, 2.5)),
            float(np.clip((2.0 * cur_c - cur_h - cur_l) / max(cur_h - cur_l, 1e-9), -1.0, 1.0)),
            float(np.clip((ema20 - ema50) / (atr_s * 3.0), -5.0, 5.0)),
        )
    return out


def aggregate_m15_into_h1(ts_h1: np.ndarray, atr14_h1: np.ndarray, m15_dict: dict[str, np.ndarray] | None) -> np.ndarray:
    n = len(ts_h1); out = np.zeros((n, 6), dtype=np.float32)
    if m15_dict is None or len(m15_dict.get("ts", [])) < 20: return out
    mt = m15_dict["ts"].astype(np.int64); mh = m15_dict["h"].astype(np.float64); ml = m15_dict["l"].astype(np.float64); mc = m15_dict["c"].astype(np.float64)
    mv = np.maximum(m15_dict["tick_count"].astype(np.float64), 1.0); mspr = np.maximum(m15_dict["median_spread"].astype(np.float64), 0.0)
    mofi = np.clip(m15_dict["tick_cvd"].astype(np.float64) / mv, -1.0, 1.0)
    mbkt = (mt // 3600) * 3600; nb = np.r_[True, mbkt[1:] != mbkt[:-1]]
    starts = np.flatnonzero(nb); ends = np.r_[starts[1:] - 1, len(mt) - 1]; uniq_bkt = mbkt[starts]
    pos = np.searchsorted(uniq_bkt, ts_h1)
    valid = (pos < len(uniq_bkt)) & (uniq_bkt[np.minimum(pos, len(uniq_bkt) - 1)] == ts_h1)
    for i in np.flatnonzero(valid):
        g = int(pos[i]); s0, s1 = int(starts[g]), int(ends[g]); cnt = s1 - s0 + 1
        if cnt < 2: continue
        atr = max(float(atr14_h1[i]), 1e-9); mid_k = s0 + (cnt // 2) - 1; c_last = mc[s1]
        lo_all = float(np.min(ml[s0 : s1 + 1])); hi_all = float(np.max(mh[s0 : s1 + 1]))
        out[i] = (
            float(np.clip((c_last - mc[mid_k]) / atr, -4.0, 4.0)),
            float(np.clip(mofi[s1] - mofi[s0], -2.0, 2.0)),
            float(np.clip((2.0 * c_last - mh[s1] - ml[s1]) / max(mh[s1] - ml[s1], 1e-9), -1.0, 1.0)),
            float(np.clip(((c_last - lo_all) - (hi_all - c_last)) / atr, -4.0, 4.0)),
            float(np.clip(math.log((mv[s1] + 1.0) / (float(np.mean(mv[s0 : s1 + 1])) + 1.0)), -3.0, 3.0)),
            float(np.clip((float(np.max(mspr[s0 : s1 + 1])) - float(np.min(mspr[s0 : s1 + 1]))) / atr, 0.0, 2.0)),
        )
    return out


def build_global_macro_table(macro_npz_path: pathlib.Path | None) -> dict[str, tuple[np.ndarray, np.ndarray]]:
    if macro_npz_path is None or not macro_npz_path.is_file(): return {}
    z = np.load(macro_npz_path, allow_pickle=False)
    def _load(sym: str):
        if f"{sym}__ts" not in z.files or f"{sym}__c" not in z.files: return None
        ts = np.asarray(z[f"{sym}__ts"], dtype=np.int64); c = np.asarray(z[f"{sym}__c"], dtype=np.float64)
        ord_i = np.argsort(ts); ts, c = ts[ord_i], c[ord_i]; _, ui = np.unique(ts, return_index=True)
        return ts[ui], np.maximum(c[ui], 1e-9)
    def _r_k(c: np.ndarray, k: int) -> np.ndarray:
        lc = np.log(c); prev = np.concatenate((np.full(k, lc[0]), lc[:-k]))
        sd = np.maximum(_roll_std(np.diff(lc, prepend=lc[0]), 60), 1e-4) * math.sqrt(float(k))
        return np.clip((lc - prev) / sd, -4.0, 4.0)
    out = {}
    if (d := _load("VIX")) is not None:
        ts, c = d; lc = np.log(c)
        out["vix_z"] = (ts, np.clip((lc - _roll_mean(lc, 60)) / np.maximum(_roll_std(lc, 60), 1e-3), -4.0, 4.0))
        out["vix_r5"] = (ts, _r_k(c, 5))
    if (d := _load("DXY")) is not None: out["dxy_r5"] = (d[0], _r_k(d[1], 5))
    if (d := _load("TNX")) is not None: out["tnx_r10"] = (d[0], _r_k(d[1], 10))
    if (d := _load("SPX")) is not None: out["spx_r10"] = (d[0], _r_k(d[1], 10))
    if (h := _load("HYG")) is not None and (t := _load("TLT")) is not None:
        ti = np.clip(np.searchsorted(t[0], h[0], side="right") - 1, 0, len(t[0]) - 1)
        out["hyg_tlt_r10"] = (h[0], _r_k(h[1] / t[1][ti], 10))
    if (g := _load("GOLD")) is not None and (o := _load("OIL")) is not None:
        oi = np.clip(np.searchsorted(o[0], g[0], side="right") - 1, 0, len(o[0]) - 1)
        out["gold_oil_r10"] = (g[0], _r_k(g[1] / o[1][oi], 10))
    disp_syms = [s for s in ("SPX", "NDX", "DAX", "GOLD", "OIL", "DXY", "EURUSD", "USDJPY", "BTCUSD") if f"{s}__c" in z.files]
    if len(disp_syms) >= 4 and (b := _load("SPX")) is not None:
        ts_b = b[0]; mat = []
        for s in disp_syms:
            sd = _load(s)
            if sd is None: continue
            ri = _r_k(sd[1], 5); idx = np.clip(np.searchsorted(sd[0], ts_b, side="right") - 1, 0, len(sd[0]) - 1)
            mat.append(ri[idx])
        if mat:
            disp = np.std(np.vstack(mat), axis=0)
            out["macro_disp"] = (ts_b, np.clip((disp - _roll_mean(disp, 60)) / np.maximum(_roll_std(disp, 60), 1e-3), -3.0, 4.0))
    return out


def align_macro_to_h1(h1_ts: np.ndarray, macro_table: dict[str, tuple[np.ndarray, np.ndarray]]) -> np.ndarray:
    n = len(h1_ts); out = np.zeros((n, 8), dtype=np.float32)
    if not macro_table: return out
    cutoff = h1_ts - 86_400
    for col, key in enumerate(("vix_z", "vix_r5", "dxy_r5", "tnx_r10", "hyg_tlt_r10", "spx_r10", "gold_oil_r10", "macro_disp")):
        if key not in macro_table: continue
        d_ts, d_val = macro_table[key]; idx = np.searchsorted(d_ts, cutoff, side="right") - 1
        valid = idx >= 0; out[valid, col] = d_val[idx[valid]].astype(np.float32)
    return out


def build_symbol_omni_panel(
    sym: str,
    tf_dicts: dict[str, dict[str, np.ndarray] | None],
    macro_table: dict[str, tuple[np.ndarray, np.ndarray]],
) -> dict[str, Any] | None:
    """Build ALL 6 raw timeframe streams (`M5, M15, H1, H4, D1, W1`) with strict closed-bar alignment
    (`tf_close_ts <= h1_close_ts`) + Standard 16D Session/Cost/Asset context + Wave 8c 72D summary + exact labels!
    """
    h1d = tf_dicts.get("h1")
    if h1d is None or len(h1d.get("ts", [])) < 300 + HORIZON_BARS:
        return None

    ts = np.asarray(h1d["ts"], dtype=np.int64)
    o = np.asarray(h1d["o"], dtype=np.float64); h = np.asarray(h1d["h"], dtype=np.float64)
    l = np.asarray(h1d["l"], dtype=np.float64); c = np.asarray(h1d["c"], dtype=np.float64)
    v = np.maximum(np.asarray(h1d["tick_count"], dtype=np.float64), 1.0)
    spr = np.maximum(np.asarray(h1d["median_spread"], dtype=np.float64), 0.0)
    cvd = np.asarray(h1d["tick_cvd"], dtype=np.float64)
    p95_spr = h1d.get("p95_spread"); tick_rv = h1d.get("tick_rv")
    vwap_dev = h1d.get("vwap_dev"); hl_order = h1d.get("hl_order")
    n = len(c)

    # 1. Build ALL 6 raw timeframe streams & strictly causal closed-bar end-index maps!
    h1_close_ts = ts + 3600
    m5_d = tf_dicts.get("m5")
    m15_d = tf_dicts.get("m15")
    h4_d = tf_dicts.get("h4") or _resample_from_h1(ts, o, h, l, c, v, spr, cvd, 14_400)
    d1_d = tf_dicts.get("d1") or _resample_from_h1(ts, o, h, l, c, v, spr, cvd, 86_400)
    w1_d = tf_dicts.get("w1") or _resample_from_h1(ts, o, h, l, c, v, spr, cvd, 604_800)

    ts_m5, st_m5 = build_raw_tf_stream(m5_d, "none")
    ts_m15, st_m15 = build_raw_tf_stream(m15_d, "none")
    _, st_h1 = build_raw_tf_stream(h1d, "h1")
    ts_h4, st_h4 = build_raw_tf_stream(h4_d, "none")
    ts_d1, st_d1 = build_raw_tf_stream(d1_d, "d1")
    ts_w1, st_w1 = build_raw_tf_stream(w1_d, "none")

    # Strict closed-bar causality: latest bar `k` whose `ts_k + tf_sec <= h1_close_ts`!
    idx_m5 = (np.searchsorted(ts_m5 + 300, h1_close_ts, side="right") - 1).astype(np.int32)
    idx_m15 = (np.searchsorted(ts_m15 + 900, h1_close_ts, side="right") - 1).astype(np.int32)
    idx_h4 = (np.searchsorted(ts_h4 + 14_400, h1_close_ts, side="right") - 1).astype(np.int32)
    idx_d1 = (np.searchsorted(ts_d1 + 86_400, h1_close_ts, side="right") - 1).astype(np.int32)
    idx_w1 = (np.searchsorted(ts_w1 + 604_800, h1_close_ts, side="right") - 1).astype(np.int32)

    # 2. Exact Wave 8c 58f core + 14 additive (8 Macro + 4 Tick-Micro + 2 Context) + 16D Standard Session/Cost/Asset!
    atr14 = _rolling_atr(h, l, c, 14); atr6 = _rolling_atr(h, l, c, 6); atr48 = _rolling_atr(h, l, c, 48)
    ema12 = _ema_causal(c, 12); ema26 = _ema_causal(c, 26); ema50 = _ema_causal(c, 50)
    def _ret(k: int) -> np.ndarray:
        r = np.zeros(n, dtype=np.float64); r[k:] = (c[k:] - c[:-k]) / (atr14[k:] * math.sqrt(k)); return np.clip(r, -5.0, 5.0)
    r1, r3, r6, r12, r24 = _ret(1), _ret(3), _ret(6), _ret(12), _ret(24)
    ema_d = np.clip((c - ema26) / (2.5 * atr14), -5.0, 5.0); ema_sl = np.clip((ema12 - ema50) / (3.0 * atr14), -5.0, 5.0)
    dc = np.r_[0.0, np.diff(c)]; abs_dc = np.abs(dc); cs_abs = np.cumsum(np.r_[0.0, abs_dc])
    teff = np.zeros(n, dtype=np.float64); teff[10:] = np.clip((c[10:] - c[:-10]) / np.maximum(cs_abs[11:] - cs_abs[1:-10], 1e-9), -1.0, 1.0)
    up = _ema_causal(np.maximum(dc, 0.0), 14); dn = _ema_causal(np.maximum(-dc, 0.0), 14)
    rsi = np.clip(2.0 * (up / np.maximum(up + dn, 1e-9)) - 1.0, -1.0, 1.0)
    rng = np.maximum(h - l, 1e-9); clv = np.clip((2.0 * c - h - l) / rng, -1.0, 1.0)
    wick = np.clip(_ema_causal(((np.minimum(o, c) - l) - (h - np.maximum(o, c))) / atr14, 4), -3.0, 3.0)
    ofi = np.clip((cvd / v) * 3.0, -3.0, 3.0)
    lv = np.log1p(v); vol_z = np.clip(lv - _ema_causal(lv, 24), -4.0, 4.0)
    atr_sqz = np.clip(np.log(atr6 / np.maximum(atr48, 1e-9)), -2.5, 2.5)
    r4a = np.zeros(n, dtype=np.float64); r4a[4:] = np.abs(c[4:] - c[:-4])
    hurst_vr = np.clip(np.log(np.maximum(_ema_causal(r4a, 24), 1e-9) / np.maximum(2.0 * _ema_causal(abs_dc, 24), 1e-9)), -2.0, 2.0)
    rng_atr = np.clip(rng / atr14 - 1.0, -2.0, 5.0); spr_atr = np.clip(spr / atr14, 0.0, 1.5)
    sec_day = (ts % 86400).astype(np.float64) / 86400.0 * (2.0 * math.pi)
    dow = ((ts // 86400 + 4) % 7).astype(np.float64) / 7.0 * (2.0 * math.pi)
    hr_sin, hr_cos, dw_sin, dw_cos = np.sin(sec_day), np.cos(sec_day), np.sin(dow), np.cos(dow)

    h1_20 = np.column_stack([r1, r3, r6, r12, r24, ema_d, ema_sl, teff, rsi, clv, wick, ofi, vol_z, atr_sqz, hurst_vr, rng_atr, spr_atr, hr_sin, hr_cos, dw_sin]).astype(np.float32)
    h4_8 = _causal_htf_8(ts, o, h, l, c, 14_400); d1_8 = _causal_htf_8(ts, o, h, l, c, 86_400)
    cum_r = np.cumsum(r1); fd = np.clip(np.convolve(cum_r, fracdiff_weights(0.40, 20), mode="full")[:n] / 3.0, -5.0, 5.0)
    levy_vp = levy_area_rolling(np.r_[0.0, np.diff(vol_z)], r1, w=8)
    htf_pullback = np.clip(0.5 * (h4_8[:, 3] + d1_8[:, 3]) * (-r1 - 0.5 * r3), -6.0, 6.0)
    trend_agree = np.clip(np.sign(h4_8[:, 3]) * np.sign(ema_d) * np.abs(teff), -1.0, 1.0)
    vol_tf_diff = np.clip(atr_sqz - d1_8[:, 5], -3.0, 3.0)
    spr_fric = np.clip(spr_atr / np.maximum(np.abs(r3) + np.abs(h4_8[:, 0]) + 0.25, 0.25), 0.0, 4.0)
    self_6 = np.column_stack([fd, levy_vp, htf_pullback, trend_agree, vol_tf_diff, spr_fric]).astype(np.float32)
    m15_6 = aggregate_m15_into_h1(ts, atr14, m15_d)
    X48 = np.nan_to_num(np.concatenate([h1_20, h4_8, d1_8, self_6, m15_6], axis=1), nan=0.0, posinf=0.0, neginf=0.0).astype(np.float32)
    macro_8 = align_macro_to_h1(ts, macro_table)

    f_p95 = np.clip(np.log(np.maximum(np.maximum(np.asarray(p95_spr, dtype=np.float64), spr) / np.maximum(spr, 1e-9), 1.0)), 0.0, 3.0) if p95_spr is not None else np.zeros(n)
    f_rv = np.clip(np.log(np.maximum(np.maximum(np.asarray(tick_rv, dtype=np.float64), 0.0) / np.maximum(atr14 / np.maximum(c, 1e-9), 1e-9), 0.05)), -3.0, 3.0) if tick_rv is not None else np.zeros(n)
    f_vwap = np.clip(np.asarray(vwap_dev, dtype=np.float64), -3.0, 3.0) if vwap_dev is not None else np.zeros(n)
    hlo_arr = np.asarray(hl_order, dtype=np.int8) if hl_order is not None else np.zeros(n, dtype=np.int8)
    f_hlo = np.clip(_ema_causal(hlo_arr.astype(np.float64), 4), -1.0, 1.0)
    tick_4 = np.column_stack([f_p95, f_rv, f_vwap, f_hlo]).astype(np.float32)

    spr2x_r_full = (2.0 * spr) / np.maximum(SL_MULT * atr14, 1e-9)
    causal_spr_ema = np.maximum(_ema_causal(spr2x_r_full, 240), 0.01)
    spr_base = _ema_causal(spr, 96); spr_spike_full = np.clip(spr / np.maximum(spr_base, 1e-9), 0.0, 10.0)
    ctx_2 = np.column_stack([np.full(n, 1.0 if sym in CRYPTO_SYMS else 0.0), np.clip(np.log(causal_spr_ema / 0.08), -2.0, 2.5)]).astype(np.float32)

    # Standard 16D Session + Execution Cost + Asset Class Metadata (100% observable standard market state!)
    hr_i = (ts // 3600) % 24
    sess_16 = np.column_stack([
        hr_sin, hr_cos, dw_sin, dw_cos,
        ((hr_i >= 0) & (hr_i < 7)).astype(np.float64),
        ((hr_i >= 7) & (hr_i < 13)).astype(np.float64),
        ((hr_i >= 13) & (hr_i < 21)).astype(np.float64),
        ((hr_i >= 12) & (hr_i < 16)).astype(np.float64),
        np.isin(hr_i, [21, 22, 23, 0]).astype(np.float64),
        np.clip(spr2x_r_full, 0.0, 1.5),
        np.clip(np.log(np.maximum(spr_spike_full, 0.2)), -1.6, 2.0),
        np.full(n, 1.0 if sym in FX_MAJOR_SYMS else 0.0),
        np.full(n, 1.0 if sym in JPY_CROSS_SYMS else 0.0),
        np.full(n, 1.0 if sym in CRYPTO_SYMS else 0.0),
        np.full(n, 1.0 if sym in INDEX_SYMS else 0.0),
        np.full(n, 1.0 if sym in METAL_OIL_SYMS else 0.0),
    ]).astype(np.float32)

    # 3. Exact Outcomes with Millisecond `hl_order` Intra-Bar SL/TP Path Resolution!
    start = max(200, H1_LEN + 2); end = n - HORIZON_BARS - 2; m = max(0, end - start)
    lr1 = np.zeros(m, dtype=np.float32); sr1 = np.zeros(m, dtype=np.float32)
    lr2 = np.zeros(m, dtype=np.float32); sr2 = np.zeros(m, dtype=np.float32)
    lmfe = np.zeros(m, dtype=np.float32); lmae = np.zeros(m, dtype=np.float32)
    smfe = np.zeros(m, dtype=np.float32); smae = np.zeros(m, dtype=np.float32)
    lr12 = np.zeros(m, dtype=np.float32); sr12 = np.zeros(m, dtype=np.float32)
    ts_exit = np.zeros(m, dtype=np.int64); spr2x_r = np.zeros(m, dtype=np.float32)
    rr_nom = TP_MULT / SL_MULT

    for k in range(m):
        i = start + k; risk = max(SL_MULT * atr14[i], 1e-9); tp_d = TP_MULT * atr14[i]
        ent = o[i + 1]; sp_ent = spr[i + 1]; spr2x_r[k] = float(2.0 * sp_ent / risk)
        hi_s = h[i + 1 : i + HORIZON_BARS + 1]; lo_s = l[i + 1 : i + HORIZON_BARS + 1]
        lmfe[k] = float(np.clip((np.max(hi_s) - ent) / risk, 0.0, 4.0)); lmae[k] = float(np.clip((ent - np.min(lo_s)) / risk, 0.0, 3.0))
        smfe[k] = float(np.clip((ent - np.min(lo_s)) / risk, 0.0, 4.0)); smae[k] = float(np.clip((np.max(hi_s) - ent) / risk, 0.0, 3.0))
        j12 = i + 12; c12 = (sp_ent + spr[j12]) / risk
        lr12[k] = float(np.clip((c[j12] - ent) / risk - c12, -2.0, 2.5)); sr12[k] = float(np.clip((ent - c[j12]) / risk - c12, -2.0, 2.5))

        l_out = (c[i + HORIZON_BARS] - ent) / risk; l_ex = i + HORIZON_BARS
        for step_k, j in enumerate(range(i + 1, i + HORIZON_BARS + 1), start=1):
            if step_k >= 2 and o[j] <= ent - risk: l_out = (o[j] - ent) / risk; l_ex = j; break
            if step_k >= 2 and o[j] >= ent + tp_d: l_out = (o[j] - ent) / risk; l_ex = j; break
            hs, ht = l[j] <= ent - risk, h[j] >= ent + tp_d
            if hs and ht: l_out = rr_nom if hlo_arr[j] > 0 else -1.0; l_ex = j; break
            if hs: l_out = -1.0; l_ex = j; break
            if ht: l_out = rr_nom; l_ex = j; break

        s_out = (ent - c[i + HORIZON_BARS]) / risk; s_ex = i + HORIZON_BARS
        for step_k, j in enumerate(range(i + 1, i + HORIZON_BARS + 1), start=1):
            if step_k >= 2 and o[j] >= ent + risk: s_out = (ent - o[j]) / risk; s_ex = j; break
            if step_k >= 2 and o[j] <= ent - tp_d: s_out = (ent - o[j]) / risk; s_ex = j; break
            hs, ht = h[j] >= ent + risk, l[j] <= ent - tp_d
            if hs and ht: s_out = rr_nom if hlo_arr[j] < 0 else -1.0; s_ex = j; break
            if hs: s_out = -1.0; s_ex = j; break
            if ht: s_out = rr_nom; s_ex = j; break

        c1_l = 0.5 * (sp_ent + spr[l_ex]) / risk; c1_s = 0.5 * (sp_ent + spr[s_ex]) / risk
        lr1[k] = float(l_out - c1_l); lr2[k] = float(l_out - 2.0 * c1_l)
        sr1[k] = float(s_out - c1_s); sr2[k] = float(s_out - 2.0 * c1_s)
        ts_exit[k] = int(ts[max(l_ex, s_ex)])

    return {
        "sym": sym, "start": start, "end": end,
        "ts_full": ts, "o_full": o, "h_full": h, "l_full": l, "c_full": c, "spr_full": spr, "atr14_full": atr14, "hlo_full": hlo_arr,
        "m5_stream": st_m5, "m5_idx": idx_m5, "m15_stream": st_m15, "m15_idx": idx_m15,
        "h1_stream": st_h1, "h4_stream": st_h4, "h4_idx": idx_h4,
        "d1_stream": st_d1, "d1_idx": idx_d1, "w1_stream": st_w1, "w1_idx": idx_w1,
        "sess_full": sess_16, "sess": sess_16[start:end],
        "X48_full": X48, "macro8_full": macro_8, "tick4_full": tick_4, "ctx2_full": ctx_2,
        "r1_full": r1, "r4_full": _ret(4), "atr_sqz_full": atr_sqz, "ema_d_full": ema_d,
        "ts": ts[start:end], "ts_exit": ts_exit,
        "lr1": lr1, "sr1": sr1, "lr2": lr2, "sr2": sr2,
        "lmfe": lmfe, "lmae": lmae, "smfe": smfe, "smae": smae, "lr12": lr12, "sr12": sr12,
        "spr2x_r": spr2x_r, "spr_spike": spr_spike_full[start:end].astype(np.float32),
    }


def enrich_cross_asset_synchronous(panels: dict[str, dict[str, Any]]) -> None:
    ts_sum: dict[int, float] = {}; ts_cnt: dict[int, int] = {}
    for d in panels.values():
        for t_val, e_val in zip(d["ts_full"], d["ema_d_full"]):
            ti = int(t_val)
            ts_sum[ti] = ts_sum.get(ti, 0.0) + (1.0 if e_val > 0.0 else (-1.0 if e_val < 0.0 else 0.0))
            ts_cnt[ti] = ts_cnt.get(ti, 0) + 1
    for sym, d in panels.items():
        ts_s = d["ts_full"]; n = len(ts_s)
        p1_sym, s1, p2_sym, s2 = PEER_MAP.get(sym, ("SPX500", 1.0, "EURUSD", 1.0))
        def _al(psym: str, sc: float):
            if psym not in panels or psym == sym:
                z = np.zeros(n, dtype=np.float64); return z, z, z
            pd = panels[psym]; pts = pd["ts_full"]; idx = np.searchsorted(pts, ts_s, side="right") - 1
            ok = (idx >= 0) & ((ts_s - pts[np.maximum(idx, 0)]) <= 4 * 3600); ic = np.maximum(idx, 0)
            return np.where(ok, sc * pd["r1_full"][ic], 0.0), np.where(ok, sc * pd["r4_full"][ic], 0.0), np.where(ok, pd["atr_sqz_full"][ic], 0.0)
        p1_r1, p1_r4, p1_vr = _al(p1_sym, s1); p2_r1, p2_r4, _ = _al(p2_sym, s2)
        sr1, sr4 = d["r1_full"], d["r4_full"]
        rel_p1 = np.clip(sr4 - p1_r4, -5.0, 5.0); rel_p2 = np.clip(sr4 - p2_r4, -5.0, 5.0)
        lm1 = levy_area_rolling(p1_r1, sr1, w=8); lm2 = levy_area_rolling(p2_r1, sr1, w=8)
        ld1 = np.clip(lm1 * np.tanh(p1_r4), -4.0, 4.0); ld2 = np.clip(lm2 * np.tanh(p2_r4), -4.0, 4.0)
        ed_self = d["ema_d_full"]; br = np.zeros(n, dtype=np.float64)
        for i in range(n):
            ti = int(ts_s[i]); c_tot = ts_cnt.get(ti, 1) - 1
            if c_tot >= 2:
                br[i] = (ts_sum[ti] - (1.0 if ed_self[i] > 0.0 else (-1.0 if ed_self[i] < 0.0 else 0.0))) / c_tot
        cross_10 = np.column_stack([p1_r1, p1_r4, p2_r4, rel_p1, rel_p2, ld1, ld2, br, lm1, p1_vr]).astype(np.float32)
        X72 = np.nan_to_num(np.concatenate([d["X48_full"], cross_10, d["macro8_full"], d["tick4_full"], d["ctx2_full"]], axis=1), nan=0.0, posinf=0.0, neginf=0.0).astype(np.float32)
        st, en = d["start"], d["end"]; d["X_full"] = X72; d["X"] = X72[st:en]
    for d in panels.values():
        del d["X48_full"], d["macro8_full"], d["tick4_full"], d["ctx2_full"], d["r1_full"], d["r4_full"], d["atr_sqz_full"], d["ema_d_full"]


def _gather_window_1d(stream: np.ndarray, end_idxs: np.ndarray, length: int) -> np.ndarray:
    B = len(end_idxs); ch = stream.shape[1]; n_src = stream.shape[0]
    out = np.zeros((B, length, ch), dtype=np.float32)
    offs = np.arange(-length + 1, 1, dtype=np.int64)
    idx_mat = end_idxs[:, None].astype(np.int64) + offs[None, :]
    valid = (idx_mat >= 0) & (idx_mat < n_src) & (end_idxs[:, None] >= 0)
    out[valid] = stream[np.clip(idx_mat, 0, n_src - 1)[valid]]
    return out


def run_7stream_causality_and_symmetry_gates() -> None:
    """Automated 7-Stream Dual Gate BEFORE ANY TRAINING:
      1. 0.00e+00 Future-Mutation Causality across ALL 6 timeframes (M5, M15, H1, H4, D1, W1) + Macro + X72!
      2. < 1e-4 Exact Price-Inversion Sign-Mask Symmetry across ALL 6 timeframes + Session16 + X72!
    """
    rng = np.random.default_rng(1301); n_h1 = 520
    t0 = 1_700_000_000 - (1_700_000_000 % 604_800)  # aligned to week boundary
    def _mk_tf(n_bars: int, step_sec: int, base_c: np.ndarray | None = None):
        ts = np.arange(n_bars, dtype=np.int64) * step_sec + t0
        c = base_c if base_c is not None else (100.0 + np.cumsum(rng.normal(0, 0.25, n_bars)))
        o = np.r_[c[0], c[:-1]]; h = np.maximum(o, c) + np.abs(rng.normal(0, 0.18, n_bars)) + 0.02
        l = np.minimum(o, c) - np.abs(rng.normal(0, 0.18, n_bars)) - 0.02
        tk = np.exp(rng.normal(4.5, 0.4, n_bars)); spr = np.full(n_bars, 0.02); cvd = rng.normal(0, 10.0, n_bars)
        vw = rng.normal(0, 0.4, n_bars); hlo = rng.choice([-1, 1], size=n_bars).astype(np.int8)
        return {"ts": ts, "o": o, "h": h, "l": l, "c": c, "tick_count": tk, "median_spread": spr, "p95_spread": spr * 1.4, "tick_cvd": cvd, "vwap_dev": vw, "hl_order": hlo}

    h1 = _mk_tf(n_h1, 3600); m5 = _mk_tf(n_h1 * 12, 300); m15 = _mk_tf(n_h1 * 4, 900)
    h4 = _mk_tf(n_h1 // 4, 14_400); d1 = _mk_tf(n_h1 // 24 + 2, 86_400); w1 = _mk_tf(n_h1 // 168 + 2, 604_800)
    d_ts = np.arange(60, dtype=np.int64) * 86_400 + (t0 - 30 * 86_400); d_v = rng.normal(0.0, 1.0, 60)
    mt1 = {"vix_z": (d_ts.copy(), d_v.copy())}; mt2 = {"vix_z": (d_ts.copy(), d_v.copy())}

    cut = 340; cut_close = int(h1["ts"][cut]) + 3600
    mt2["vix_z"][1][d_ts > int(h1["ts"][cut]) - 86_400] += 99.0
    def _mut(d: dict[str, np.ndarray], step_sec: int):
        out = {k: v.copy() for k, v in d.items()}
        mask = (out["ts"] + step_sec) > cut_close
        for fld in ("o", "h", "l", "c"): out[fld][mask] += 50.0
        return out
    tfs1 = {"m5": m5, "m15": m15, "h1": h1, "h4": h4, "d1": d1, "w1": w1}
    tfs2 = {"m5": _mut(m5, 300), "m15": _mut(m15, 900), "h1": _mut(h1, 3600), "h4": _mut(h4, 14_400), "d1": _mut(d1, 86_400), "w1": _mut(w1, 604_800)}

    p1 = {"EURUSD": build_symbol_omni_panel("EURUSD", tfs1, mt1), "GBPUSD": build_symbol_omni_panel("GBPUSD", tfs1, mt1)}
    p2 = {"EURUSD": build_symbol_omni_panel("EURUSD", tfs2, mt2), "GBPUSD": build_symbol_omni_panel("GBPUSD", tfs2, mt2)}
    enrich_cross_asset_synchronous(p1); enrich_cross_asset_synchronous(p2)
    rel_cut = cut - p1["EURUSD"]["start"]
    dx = float(np.max(np.abs(p1["EURUSD"]["X"][: rel_cut + 1] - p2["EURUSD"]["X"][: rel_cut + 1])))
    d_streams = {}
    for name, ln in (("m5", M5_LEN), ("m15", M15_LEN), ("h1", H1_LEN), ("h4", H4_LEN), ("d1", D1_LEN), ("w1", W1_LEN)):
        idx_k = np.array([cut], dtype=np.int32)
        ei1 = idx_k if name == "h1" else p1["EURUSD"][f"{name}_idx"][idx_k]
        ei2 = idx_k if name == "h1" else p2["EURUSD"][f"{name}_idx"][idx_k]
        w1_a = _gather_window_1d(p1["EURUSD"][f"{name}_stream"], ei1, ln)
        w2_a = _gather_window_1d(p2["EURUSD"][f"{name}_stream"], ei2, ln)
        d_streams[name] = float(np.max(np.abs(w1_a - w2_a)))
    assert dx == 0.0 and all(v == 0.0 for v in d_streams.values()), f"WAVE 13 CAUSALITY BREACH: dx={dx}, streams={d_streams}"

    # Gate 2: Exact Price-Inversion Sign-Mask Symmetry across ALL 6 timeframes + Session16 + X72!
    def _inv(d: dict[str, np.ndarray]):
        out = {k: v.copy() for k, v in d.items()}
        out["o"] = 300.0 - d["o"]; out["h"] = 300.0 - d["l"]; out["l"] = 300.0 - d["h"]; out["c"] = 300.0 - d["c"]
        out["tick_cvd"] = -d["tick_cvd"]; out["vwap_dev"] = -d["vwap_dev"]; out["hl_order"] = -d["hl_order"]
        return out
    tfs_inv = {k: _inv(v) for k, v in tfs1.items()}
    po = {"EURUSD": build_symbol_omni_panel("EURUSD", tfs1, mt1), "GBPUSD": build_symbol_omni_panel("GBPUSD", tfs1, mt1), "USDJPY": build_symbol_omni_panel("USDJPY", tfs_inv, mt1)}
    pi = {"EURUSD": build_symbol_omni_panel("EURUSD", tfs_inv, mt1), "GBPUSD": build_symbol_omni_panel("GBPUSD", tfs_inv, mt1), "USDJPY": build_symbol_omni_panel("USDJPY", tfs1, mt1)}
    enrich_cross_asset_synchronous(po); enrich_cross_asset_synchronous(pi)
    ex = float(np.max(np.abs(pi["EURUSD"]["X"] - po["EURUSD"]["X"] * SIGN_MASK_72)))
    es = float(np.max(np.abs(pi["EURUSD"]["sess"] - po["EURUSD"]["sess"] * SESS_SIGN_16)))
    s_errs = {}
    for name, sm in (("m5", RAW_SIGN_12), ("m15", RAW_SIGN_12), ("h1", RAW_SIGN_14), ("h4", RAW_SIGN_12), ("d1", RAW_SIGN_14), ("w1", RAW_SIGN_12)):
        s_errs[name] = float(np.max(np.abs(pi["EURUSD"][f"{name}_stream"] - po["EURUSD"][f"{name}_stream"] * sm)))
    assert ex < 1e-4 and es < 1e-4 and all(v < 1e-4 for v in s_errs.values()), f"SIGN_MASK BREACH: ex={ex}, es={es}, s={s_errs}"
    print(f"  [WAVE 13 7-STREAM DUAL GATE PASS] Causality=(X72:{dx:.2e}, 6TF_max:{max(d_streams.values()):.2e}) | Price-Inversion=(X72:{ex:.2e}, Sess16:{es:.2e}, 6TF_max:{max(s_errs.values()):.2e})", flush=True)


# ------------------------------------------------------------------ 2. ~380M Total / ~255M Active Omni-MTF Foundation Architecture

class RMSNorm(nn.Module):
    def __init__(self, dim: int, eps: float = 1e-6) -> None:
        super().__init__()
        self.weight = nn.Parameter(torch.ones(dim)); self.eps = eps
    def forward(self, x: torch.Tensor) -> torch.Tensor:
        return x * torch.rsqrt(x.pow(2).mean(dim=-1, keepdim=True) + self.eps) * self.weight


class SwiGLU(nn.Module):
    def __init__(self, dim: int, hidden_dim: int, dropout: float = 0.0) -> None:
        super().__init__()
        self.w12 = nn.Linear(dim, hidden_dim * 2, bias=False)
        self.w3 = nn.Linear(hidden_dim, dim, bias=False)
        self.drop = nn.Dropout(dropout) if dropout > 0.0 else nn.Identity()
    def forward(self, x: torch.Tensor) -> torch.Tensor:
        a, b = self.w12(x).chunk(2, dim=-1)
        return self.w3(self.drop(F.silu(a) * b))


class GatedCausalHyenaBlock(nn.Module):
    def __init__(self, dim: int, dilation: int, dropout: float = 0.22) -> None:
        super().__init__()
        self.dilation = dilation
        self.norm = RMSNorm(dim); self.in_proj = nn.Linear(dim, dim * 2, bias=False)
        self.dw_conv = nn.Conv1d(dim, dim, kernel_size=5, dilation=dilation, groups=dim)
        self.out_proj = nn.Linear(dim, dim, bias=False); self.drop = nn.Dropout(dropout)
    def forward(self, x: torch.Tensor) -> torch.Tensor:
        u, g = self.in_proj(self.norm(x)).chunk(2, dim=-1)
        uc = self.dw_conv(F.pad(u.transpose(1, 2), (4 * self.dilation, 0))).transpose(1, 2)
        return x + self.drop(self.out_proj(F.silu(g) * uc))


class CausalTransformerBlock(nn.Module):
    def __init__(self, dim: int, n_heads: int, ffn_mult: float = 2.5, dropout: float = 0.22) -> None:
        super().__init__()
        self.n_heads = n_heads; self.dh = dim // n_heads
        self.n1 = RMSNorm(dim); self.qkv = nn.Linear(dim, dim * 3, bias=False); self.o = nn.Linear(dim, dim, bias=False)
        self.n2 = RMSNorm(dim); self.ffn = SwiGLU(dim, int(dim * ffn_mult), dropout=dropout); self.drop = nn.Dropout(dropout)
    def forward(self, x: torch.Tensor) -> torch.Tensor:
        B, T, D = x.shape
        q, k, v = self.qkv(self.n1(x)).view(B, T, 3, self.n_heads, self.dh).unbind(dim=2)
        attn = F.scaled_dot_product_attention(q.transpose(1, 2), k.transpose(1, 2), v.transpose(1, 2), is_causal=True)
        x = x + self.drop(self.o(attn.transpose(1, 2).contiguous().view(B, T, D)))
        return x + self.drop(self.ffn(self.n2(x)))


class Falcon23DualBranchLayer(nn.Module):
    """Exact arXiv:2608.27763 Falcon-2 (per-channel plasticity) + Falcon-3 (B=4 bounded rehearsal) on pooled TF tokens."""
    def __init__(self, dim: int, n_heads: int = 4, d_head: int = 32, rehearsal_b: int = 4, dropout: float = 0.22) -> None:
        super().__init__()
        self.n_heads = n_heads; self.d_head = d_head; self.rehearsal_b = rehearsal_b; inner = n_heads * d_head
        self.norm = RMSNorm(dim)
        self.f2_qkv = nn.Linear(dim, inner * 3, bias=False); self.f2_beta = nn.Linear(dim, inner); self.f2_lam = nn.Linear(dim, n_heads)
        self.f3_qkv = nn.Linear(dim, inner * 3, bias=False); self.f3_beta = nn.Linear(dim, n_heads); self.f3_lam = nn.Linear(dim, n_heads)
        with torch.no_grad():
            self.f2_beta.bias.copy_(torch.linspace(-1.8, 0.9, d_head).repeat(n_heads))
            self.f2_lam.bias.fill_(-2.0); self.f3_beta.bias.fill_(-0.3); self.f3_lam.bias.fill_(-2.0)
        self.out_proj = nn.Linear(inner * 2, dim, bias=False); self.drop = nn.Dropout(dropout)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        B, T, _ = x.shape; H = self.n_heads; dh = self.d_head; xn = self.norm(x)
        q2, k2, v2 = self.f2_qkv(xn).view(B, T, 3, H, dh).unbind(dim=2)
        phi_q2 = torch.tanh(q2); x2 = torch.zeros_like(k2); x2[:, 1:] = torch.tanh(k2[:, :-1])
        beta2 = 1.92 * torch.sigmoid(self.f2_beta(xn)).view(B, T, H, dh)
        lam2 = 0.02 + 0.35 * torch.sigmoid(self.f2_lam(xn)).view(B, T, H, 1)
        eta2 = beta2 / (x2.pow(2).sum(dim=-1, keepdim=True) + lam2 + 1e-5); dec2 = 1.0 - lam2 * eta2
        S2 = x.new_zeros(B, H, dh, dh); o2_list = [x.new_zeros(B, H, dh)]
        for t in range(1, T):
            xt = x2[:, t]; rt = v2[:, t] - torch.einsum("bhkd,bhk->bhd", S2, xt)
            S2 = S2 * dec2[:, t].unsqueeze(-2) + xt.unsqueeze(-1) * (eta2[:, t] * rt).unsqueeze(-2)
            o2_list.append(torch.einsum("bhkd,bhk->bhd", S2, phi_q2[:, t]))
        o2 = torch.stack(o2_list, dim=1).reshape(B, T, H * dh)

        q3, k3, v3 = self.f3_qkv(xn).view(B, T, 3, H, dh).unbind(dim=2)
        phi_q3 = torch.tanh(q3); x3 = torch.zeros_like(k3); x3[:, 1:] = torch.tanh(k3[:, :-1])
        beta3 = 1.92 * torch.sigmoid(self.f3_beta(xn)).view(B, T, H, 1)
        lam3 = 0.02 + 0.35 * torch.sigmoid(self.f3_lam(xn)).view(B, T, H, 1)
        x3_sq = x3.pow(2).sum(dim=-1, keepdim=True)
        S3 = x.new_zeros(B, H, dh, dh); o3_list = [x.new_zeros(B, H, dh)]; win = self.rehearsal_b
        for t in range(1, T):
            s0 = max(1, t - win + 1); xw = x3[:, s0 : t + 1]; yw = v3[:, s0 : t + 1]; bt = float(t - s0 + 1)
            eta3 = beta3[:, t] / (x3_sq[:, s0 : t + 1].mean(dim=1) + lam3[:, t] + 1e-5)
            pred_w = torch.einsum("bhkd,bwhk->bwhd", S3, xw)
            S3 = (1.0 - eta3 * lam3[:, t]).unsqueeze(-1) * S3 + eta3.unsqueeze(-1) * (torch.einsum("bwhk,bwhd->bhkd", xw, yw - pred_w) / bt)
            o3_list.append(torch.einsum("bhkd,bhk->bhd", S3, phi_q3[:, t]))
        o3 = torch.stack(o3_list, dim=1).reshape(B, T, H * dh)
        return x + self.drop(self.out_proj(torch.cat([o2, o3], dim=-1)))


class HighActiveSparseMoE(nn.Module):
    """High-Active TPU/GPU Sparse SwiGLU MoE: 2 always-on shared experts + 8 routed experts (top-4 active -> 6/10 active!)."""
    def __init__(self, dim: int, hidden_dim: int, n_shared: int = 2, n_experts: int = 8, top_k: int = 4, dropout: float = 0.22) -> None:
        super().__init__()
        self.n_experts = n_experts; self.top_k = top_k; self.n_shared = n_shared
        self.router = nn.Linear(dim, n_experts, bias=False)
        self.shared = SwiGLU(dim, hidden_dim * n_shared, dropout=dropout)
        self.experts = nn.ModuleList([SwiGLU(dim, hidden_dim, dropout=dropout) for _ in range(n_experts)])

    def forward(self, x: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
        probs = F.softmax(self.router(x), dim=-1)
        top_v, top_i = torch.topk(probs, k=self.top_k, dim=-1)
        top_v = top_v / (top_v.sum(dim=-1, keepdim=True) + 1e-6)
        weights = torch.zeros_like(probs).scatter_(-1, top_i, top_v)
        exp_stack = torch.stack([e(x) for e in self.experts], dim=-2)
        routed = (exp_stack * weights.unsqueeze(-1)).sum(dim=-2)
        imp = probs.reshape(-1, self.n_experts).mean(dim=0)
        load = (weights > 0).float().reshape(-1, self.n_experts).mean(dim=0)
        return self.shared(x) + routed, self.n_experts * (imp * load).sum()


class CrossMTFMoEBlock(nn.Module):
    def __init__(self, dim: int, n_heads: int, moe_hidden: int, dropout: float = 0.22) -> None:
        super().__init__()
        self.n_heads = n_heads; self.dh = dim // n_heads
        self.n1 = RMSNorm(dim); self.qkv = nn.Linear(dim, dim * 3, bias=False); self.o = nn.Linear(dim, dim, bias=False)
        self.n2 = RMSNorm(dim); self.moe = HighActiveSparseMoE(dim, moe_hidden, n_shared=2, n_experts=8, top_k=4, dropout=dropout)
        self.drop = nn.Dropout(dropout)
    def forward(self, x: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
        B, T, D = x.shape
        q, k, v = self.qkv(self.n1(x)).view(B, T, 3, self.n_heads, self.dh).unbind(dim=2)
        attn = F.scaled_dot_product_attention(q.transpose(1, 2), k.transpose(1, 2), v.transpose(1, 2))
        x = x + self.drop(self.o(attn.transpose(1, 2).contiguous().view(B, T, D)))
        m_out, lb = self.moe(self.n2(x))
        return x + self.drop(m_out), lb


WAVE13_SCALE = os.environ.get("WAVE13_SCALE", "kaggle").strip().lower()

SCALE_CONFIGS: dict[str, dict[str, Any]] = {
    "kaggle": dict(d_tf=512, d_h1=768, d_fuse=1280, moe_hidden=1280, n_fuse_layers=6, n_fuse_heads=16, d_dory=1024, n_loops=6),
    "ada":    dict(d_tf=256, d_h1=384, d_fuse=512,  moe_hidden=512,  n_fuse_layers=4, n_fuse_heads=8,  d_dory=512,  n_loops=6),
}


class NexusV13OmniMTF380M(nn.Module):
    """~402M-Total / ~284M-Active (`kaggle`) or ~58M-Total / ~41M-Active (`ada`) 6-Timeframe Raw-Candle Multi-Scale Foundation Trader!
    Encodes ALL 6 canonical tick-rebuilt timeframes (`M5, M15, H1, H4, D1, W1`) + Standard Session/Cost/Macro context
    end-to-end with Cross-Timeframe Sparse-MoE Confirmation Attention + SwiGLU-Dory K=6 Iterative Reasoning!
    """
    def __init__(
        self,
        d_tf: int = 512,
        d_h1: int = 768,
        d_fuse: int = 1280,
        moe_hidden: int = 1280,
        n_fuse_layers: int = 6,
        n_fuse_heads: int = 16,
        d_dory: int = 1024,
        n_loops: int = 6,
        dropout: float = 0.24,
        use_ckpt: bool = False,
    ) -> None:
        super().__init__()
        self.use_ckpt = use_ckpt; self.n_loops = n_loops; self.d_fuse = d_fuse
        tf_heads = max(4, d_tf // 64); h1_f_heads = max(4, d_h1 // 128); tf_f_heads = max(2, d_tf // 128)

        # 1. Six Dedicated Native Raw-Timeframe Encoders (all strictly causal!)
        # M5 (96x12) -> Hyena + Falcon23(T=12) -> 6 tokens
        self.m5_in = nn.Linear(M5_CH, d_tf)
        self.m5_hyena = nn.ModuleList([GatedCausalHyenaBlock(d_tf, dil, dropout) for dil in (1, 2, 4, 8)])
        self.m5_f23 = Falcon23DualBranchLayer(d_tf, n_heads=tf_f_heads, d_head=32, rehearsal_b=4, dropout=dropout)
        self.m5_to_f = nn.Linear(d_tf, d_fuse, bias=False)

        # M15 (64x12) -> Hyena + Falcon23(T=16) -> 6 tokens
        self.m15_in = nn.Linear(M15_CH, d_tf)
        self.m15_hyena = nn.ModuleList([GatedCausalHyenaBlock(d_tf, dil, dropout) for dil in (1, 2, 4, 8)])
        self.m15_f23 = Falcon23DualBranchLayer(d_tf, n_heads=tf_f_heads, d_head=32, rehearsal_b=4, dropout=dropout)
        self.m15_to_f = nn.Linear(d_tf, d_fuse, bias=False)

        # H1 (96x14) -> Deep 5L Hyena + Falcon23(T=16) -> 8 tokens
        self.h1_in = nn.Linear(H1_CH, d_h1)
        self.h1_hyena = nn.ModuleList([GatedCausalHyenaBlock(d_h1, dil, dropout) for dil in (1, 2, 4, 8, 16)])
        self.h1_f23 = Falcon23DualBranchLayer(d_h1, n_heads=h1_f_heads, d_head=32, rehearsal_b=4, dropout=dropout)
        self.h1_to_f = nn.Linear(d_h1, d_fuse, bias=False)

        # H4 (64x12) -> 3L Causal Transformer + Falcon23(T=16) -> 6 tokens
        self.h4_in = nn.Linear(H4_CH, d_tf); self.h4_pos = nn.Parameter(torch.randn(1, H4_LEN, d_tf) * 0.02)
        self.h4_tr = nn.ModuleList([CausalTransformerBlock(d_tf, tf_heads, 2.5, dropout) for _ in range(3)])
        self.h4_f23 = Falcon23DualBranchLayer(d_tf, n_heads=tf_f_heads, d_head=32, rehearsal_b=4, dropout=dropout)
        self.h4_to_f = nn.Linear(d_tf, d_fuse, bias=False)

        # D1 (96x14) -> 3L Causal Transformer -> 6 tokens
        self.d1_in = nn.Linear(D1_CH, d_tf); self.d1_pos = nn.Parameter(torch.randn(1, D1_LEN, d_tf) * 0.02)
        self.d1_tr = nn.ModuleList([CausalTransformerBlock(d_tf, tf_heads, 2.5, dropout) for _ in range(3)])
        self.d1_to_f = nn.Linear(d_tf, d_fuse, bias=False)

        # W1 (52x12) -> 2L Causal Transformer -> 4 tokens
        self.w1_in = nn.Linear(W1_CH, d_tf); self.w1_pos = nn.Parameter(torch.randn(1, W1_LEN, d_tf) * 0.02)
        self.w1_tr = nn.ModuleList([CausalTransformerBlock(d_tf, tf_heads, 2.5, dropout) for _ in range(2)])
        self.w1_to_f = nn.Linear(d_tf, d_fuse, bias=False)

        # Standard Session/Market/Cost token + 9 Semantic Context/Summary tokens (from X72)
        self.sess_proj = nn.Linear(SESS_DIM, d_fuse)
        self.g_freqs = nn.ParameterList([nn.Parameter(torch.randn(b - a, 6) * 0.35) for a, b in FEAT_GROUPS])
        self.g_projs = nn.ModuleList([nn.Linear((b - a) * 13, d_fuse) for a, b in FEAT_GROUPS])

        # 2. Cross-Timeframe Multi-Timeframe Confirmation Sparse-MoE Transformer (47 tokens!)
        # Tokens: [CLS(1), M5(6), M15(6), H1(8), H4(6), D1(6), W1(4), Sess(1), X72_groups(9)] = 47 tokens
        self.cls_tok = nn.Parameter(torch.randn(1, 1, d_fuse) * 0.02)
        self.tf_type_emb = nn.Embedding(8, d_fuse)
        self.fuse_pos = nn.Parameter(torch.randn(1, 47, d_fuse) * 0.02)
        self.fuse_blocks = nn.ModuleList([CrossMTFMoEBlock(d_fuse, n_heads=n_fuse_heads, moe_hidden=moe_hidden, dropout=dropout) for _ in range(n_fuse_layers)])
        self.fuse_norm = RMSNorm(d_fuse)

        # 3. Deep SwiGLU-Dory K=6 Iterative Reasoning Head (d=1024)
        self.dory_in = nn.Linear(d_fuse * 2, d_dory)
        self.drop = nn.Dropout(dropout)
        self.loop_norm = RMSNorm(d_dory)
        self.loop_swiglu = SwiGLU(d_dory * 2, d_dory * 2, dropout=dropout)
        self.loop_proj = nn.Linear(d_dory * 2, d_dory, bias=False)
        self.loop_gate = nn.Linear(d_dory * 2, d_dory)

        self.head_cls = nn.Linear(d_dory, 3)
        self.head_quant = nn.Linear(d_dory, 2 * N_QUANTILES)
        self.head_mfe_mae = nn.Linear(d_dory, 4)
        self.head_r12 = nn.Linear(d_dory, 2)

        self.register_buffer("sign_x", torch.from_numpy(SIGN_MASK_72))
        self.register_buffer("sign_s", torch.from_numpy(SESS_SIGN_16))
        self.register_buffer("sign_12", torch.from_numpy(RAW_SIGN_12))
        self.register_buffer("sign_14", torch.from_numpy(RAW_SIGN_14))
        self.register_buffer("tok_types", torch.tensor([0] + [1]*6 + [2]*6 + [3]*8 + [4]*6 + [5]*6 + [6]*4 + [7]*10, dtype=torch.long))

    def param_summary(self) -> tuple[int, int]:
        total = sum(p.numel() for p in self.parameters())
        inactive = 0
        for blk in self.fuse_blocks:
            per_exp = sum(p.numel() for p in blk.moe.experts[0].parameters())
            inactive += (blk.moe.n_experts - blk.moe.top_k) * per_exp
        return total, total - inactive

    def _run_blk(self, blk, x):
        if self.use_ckpt and self.training:
            return grad_ckpt(blk, x, use_reentrant=False)
        return blk(x)

    def forward_single(self, x72, sess16, s_m5, s_m15, s_h1, s_h4, s_d1, s_w1):
        B = x72.shape[0]
        # M5 (96 -> pool stride 8 -> T=12 -> Falcon23 -> last 6 tokens!)
        hm5 = F.silu(self.m5_in(s_m5))
        for hl in self.m5_hyena: hm5 = hl(hm5)
        tm5 = self.m5_to_f(self.m5_f23(hm5[:, 7::8, :])[:, -6:, :])

        # M15 (64 -> pool stride 4 -> T=16 -> Falcon23 -> 6 causally spaced tokens!)
        hm15 = F.silu(self.m15_in(s_m15))
        for hl in self.m15_hyena: hm15 = hl(hm15)
        tm15 = self.m15_to_f(self.m15_f23(hm15[:, 3::4, :])[:, [1, 4, 7, 10, 13, 15], :])

        # H1 (96 -> pool stride 6 -> T=16 -> Falcon23 -> 8 causally spaced tokens!)
        hh1 = F.silu(self.h1_in(s_h1))
        for hl in self.h1_hyena: hh1 = hl(hh1)
        th1 = self.h1_to_f(self.h1_f23(hh1[:, 5::6, :])[:, [1, 3, 5, 7, 9, 11, 13, 15], :])

        # H4 (64 -> 3L Causal Tr -> pool stride 4 -> T=16 -> Falcon23 -> 6 tokens!)
        hh4 = F.silu(self.h4_in(s_h4)) + self.h4_pos
        for tb in self.h4_tr: hh4 = self._run_blk(tb, hh4)
        th4 = self.h4_to_f(self.h4_f23(hh4[:, 3::4, :])[:, [1, 4, 7, 10, 13, 15], :])

        # D1 (96 -> 3L Causal Tr -> 6 tokens!)
        hd1 = F.silu(self.d1_in(s_d1)) + self.d1_pos
        for tb in self.d1_tr: hd1 = self._run_blk(tb, hd1)
        td1 = self.d1_to_f(hd1[:, [15, 31, 47, 63, 79, 95], :])

        # W1 (52 -> 2L Causal Tr -> 4 tokens!)
        hw1 = F.silu(self.w1_in(s_w1)) + self.w1_pos
        for tb in self.w1_tr: hw1 = self._run_blk(tb, hw1)
        tw1 = self.w1_to_f(hw1[:, [12, 25, 38, 51], :])

        # Standard Session/Market token + 9 X72 semantic context tokens
        tsess = F.silu(self.sess_proj(sess16)).unsqueeze(1)
        t_ctx = []
        for (a, b), freq, proj in zip(FEAT_GROUPS, self.g_freqs, self.g_projs):
            xg = x72[:, a:b]; ang = 2.0 * math.pi * xg.unsqueeze(-1) * freq.unsqueeze(0)
            t_ctx.append(F.silu(proj(torch.cat([xg, torch.sin(ang).flatten(1), torch.cos(ang).flatten(1)], dim=1))).unsqueeze(1))

        tokens = torch.cat([self.cls_tok.expand(B, -1, -1), tm5, tm15, th1, th4, td1, tw1, tsess] + t_ctx, dim=1)
        tokens = tokens + self.fuse_pos + self.tf_type_emb(self.tok_types).unsqueeze(0)

        lb_total = x72.new_zeros(())
        for blk in self.fuse_blocks:
            tokens, lb = self._run_blk(blk, tokens); lb_total = lb_total + lb
        tokens = self.fuse_norm(tokens)
        # Pool CLS + mean of the latest token of each of the 6 timeframes (indices 6, 12, 20, 26, 32, 36)!
        mtf_latest = tokens[:, [6, 12, 20, 26, 32, 36], :].mean(dim=1)
        h0 = F.silu(self.dory_in(torch.cat([tokens[:, 0, :], mtf_latest], dim=1)))

        h = h0; l_mid = q_mid = None
        for step in range(self.n_loops):
            inp = torch.cat([self.loop_norm(h), h0], dim=1)
            h = h + self.drop(torch.sigmoid(self.loop_gate(inp)) * self.loop_proj(self.loop_swiglu(inp)))
            if step == 2:
                hm = self.loop_norm(h); l_mid = self.head_cls(hm); q_mid = self.head_quant(hm).view(B, 2, N_QUANTILES)
        hf = self.loop_norm(h)
        return self.head_cls(hf), self.head_quant(hf).view(B, 2, N_QUANTILES), F.softplus(self.head_mfe_mae(hf)), self.head_r12(hf), l_mid, q_mid, lb_total / len(self.fuse_blocks)

    def forward(self, x72, sess16, s_m5, s_m15, s_h1, s_h4, s_d1, s_w1):
        lp, qp, mp, r12p, lmp, qmp, lbp = self.forward_single(x72, sess16, s_m5, s_m15, s_h1, s_h4, s_d1, s_w1)
        ln, qn, mn, r12n, lmn, qmn, lbn = self.forward_single(
            x72 * self.sign_x, sess16 * self.sign_s,
            s_m5 * self.sign_12, s_m15 * self.sign_12, s_h1 * self.sign_14,
            s_h4 * self.sign_12, s_d1 * self.sign_14, s_w1 * self.sign_12,
        )
        return (
            0.5 * (lp + ln[:, [1, 0, 2]]), 0.5 * (qp + qn[:, [1, 0], :]), 0.5 * (mp + mn[:, [2, 3, 0, 1]]),
            0.5 * (r12p + r12n[:, [1, 0]]), 0.5 * (lmp + lmn[:, [1, 0, 2]]), 0.5 * (qmp + qmn[:, [1, 0], :]),
            0.5 * (lbp + lbn),
        )


class NexusV11EdgeXLStudent(nn.Module):
    """Exact bit-for-bit twin of `crates/talyon-ai/src/nexus_v11.rs::NexusV11EdgeProModel` scaled to 2.47M params!"""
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


def pinball_quantile_loss(pred_q: torch.Tensor, target: torch.Tensor) -> torch.Tensor:
    taus = pred_q.new_tensor(QUANTILE_TAUS).view(1, 1, N_QUANTILES)
    diff = target.unsqueeze(-1) - pred_q
    return torch.maximum(taus * diff, (taus - 1.0) * diff).mean()


# ------------------------------------------------------------------ 3. Exact Wave 8c Learner-1 + Rust-Parity DoryExitCritic v2.2

@dataclasses.dataclass
class LearnerEpisode:
    symbol: str; session_bucket: int; vol_bucket: int; side: int
    realized_r: float; slippage_r: float; exit_ts: int; fingerprint: np.ndarray


@dataclasses.dataclass
class RegimeNode:
    symbol: str; session_bucket: int; vol_bucket: int; centroid: np.ndarray
    long_weight: float; short_weight: float; long_mean_r: float; short_mean_r: float
    mean_slippage_r: float; contradiction_score: float; last_updated_ts: int
    @property
    def total_weight(self) -> float: return self.long_weight + self.short_weight


@dataclasses.dataclass
class MemoryContext:
    buy_bias_r: float = 0.0; sell_bias_r: float = 0.0; expected_slippage_r: float = 0.0
    regime_trust: float = 0.0; effective_samples: float = 0.0; regime_shift_detected: bool = False


def _cos(a: np.ndarray, b: np.ndarray) -> float:
    na = float(np.linalg.norm(a)); nb = float(np.linalg.norm(b))
    return float(np.clip(float(np.dot(a, b)) / (na * nb), -1.0, 1.0)) if (na > 1e-6 and nb > 1e-6) else 0.0


class LearnerMemoryGraph:
    def __init__(self) -> None:
        self.half_life_days = 45.0; self.trust_saturation_trades = 12.0; self.max_episodes = 8_000
        self.max_nodes = 192; self.min_prune_weight = 0.30; self.contradiction_fast_alpha = 0.35
        self.episodes: list[LearnerEpisode] = []; self.nodes: list[RegimeNode] = []

    def ingest_settled_trade(self, ep: LearnerEpisode, now_ts: int) -> bool:
        if ep.exit_ts > now_ts: return False
        self.episodes.append(ep)
        if len(self.episodes) > self.max_episodes: self.episodes = self.episodes[-self.max_episodes :]
        return True

    def dream(self, now_ts: int) -> None:
        elig = [e for e in self.episodes if e.exit_ts <= now_ts]
        if not elig: return
        hl_s = self.half_life_days * 86_400.0; ln2 = math.log(2.0)
        for n in self.nodes:
            age = max(0, now_ts - n.last_updated_ts)
            if age > 0:
                dec = math.exp(-ln2 * age / hl_s); n.long_weight *= dec; n.short_weight *= dec; n.contradiction_score *= dec
        for ep in elig:
            ep_w = math.exp(-ln2 * max(0, now_ts - ep.exit_ts) / hl_s)
            if ep_w < 0.05: continue
            best_i = -1; best_s = 0.55
            for idx, n in enumerate(self.nodes):
                if n.symbol == ep.symbol and n.session_bucket == ep.session_bucket and n.vol_bucket == ep.vol_bucket:
                    s = _cos(n.centroid, ep.fingerprint)
                    if s >= best_s: best_s = s; best_i = idx
            if best_i >= 0:
                n = self.nodes[best_i]; old_t = max(n.total_weight, 1e-6)
                if ep.side > 0:
                    if n.long_weight >= 2.0 and (n.long_mean_r * ep.realized_r) < -0.04:
                        n.contradiction_score = min(10.0, n.contradiction_score + 0.55); a = self.contradiction_fast_alpha
                        n.long_mean_r = (1.0 - a) * n.long_mean_r + a * ep.realized_r; n.long_weight = n.long_weight * 0.72 + ep_w
                    else:
                        nw = n.long_weight + ep_w; n.long_mean_r = (n.long_mean_r * n.long_weight + ep.realized_r * ep_w) / max(nw, 1e-9); n.long_weight = nw
                else:
                    if n.short_weight >= 2.0 and (n.short_mean_r * ep.realized_r) < -0.04:
                        n.contradiction_score = min(10.0, n.contradiction_score + 0.55); a = self.contradiction_fast_alpha
                        n.short_mean_r = (1.0 - a) * n.short_mean_r + a * ep.realized_r; n.short_weight = n.short_weight * 0.72 + ep_w
                    else:
                        nw = n.short_weight + ep_w; n.short_mean_r = (n.short_mean_r * n.short_weight + ep.realized_r * ep_w) / max(nw, 1e-9); n.short_weight = nw
                nt = max(n.total_weight, 1e-6); n.mean_slippage_r = (n.mean_slippage_r * old_t + ep.slippage_r * ep_w) / nt
                mix = float(np.clip(ep_w / nt, 0.02, 0.5)); n.centroid = (n.centroid * (1.0 - mix) + ep.fingerprint * mix).astype(np.float32)
                n.last_updated_ts = max(now_ts, n.last_updated_ts)
            else:
                self.nodes.append(RegimeNode(ep.symbol, ep.session_bucket, ep.vol_bucket, ep.fingerprint.copy(), ep_w if ep.side > 0 else 0.0, ep_w if ep.side < 0 else 0.0, ep.realized_r if ep.side > 0 else 0.0, ep.realized_r if ep.side < 0 else 0.0, ep.slippage_r, 0.0, now_ts))
        self.nodes = [n for n in self.nodes if n.total_weight >= self.min_prune_weight]
        if len(self.nodes) > self.max_nodes:
            self.nodes.sort(key=lambda n: n.total_weight, reverse=True); self.nodes = self.nodes[: self.max_nodes]

    def retrieve_context(self, symbol: str, sess: int, vol_b: int, fp8: np.ndarray, now_ts: int) -> MemoryContext:
        hl_s = self.half_life_days * 86_400.0; ln2 = math.log(2.0); bn = bd = sn = sd = sln = sld = cn = 0.0
        for n in self.nodes:
            if n.symbol != symbol: continue
            bm = 1.0 if (n.session_bucket == sess and n.vol_bucket == vol_b) else (0.45 if n.vol_bucket == vol_b else 0.0)
            if bm == 0.0: continue
            s = _cos(n.centroid, fp8); sw = (0.25 + 0.75 * s) if s > 0.25 else 0.25
            k = bm * sw * math.exp(-ln2 * max(0, now_ts - n.last_updated_ts) / hl_s)
            lw, shw = n.long_weight * k, n.short_weight * k
            bn += lw * n.long_mean_r; bd += lw; sn += shw * n.short_mean_r; sd += shw
            tw = lw + shw; sln += tw * n.mean_slippage_r; sld += tw; cn += tw * n.contradiction_score
        if sld <= 1e-6: return MemoryContext()
        ac = cn / sld; st = float(np.clip(sld / (sld + self.trust_saturation_trades), 0.0, 1.0)); stab = float(np.clip(1.0 / (1.0 + 0.5 * ac), 0.15, 1.0))
        return MemoryContext(float(np.clip(bn / bd, -1.5, 1.5)) if bd > 1e-6 else 0.0, float(np.clip(sn / sd, -1.5, 1.5)) if sd > 1e-6 else 0.0, float(np.clip(sln / sld, 0.0, 3.0)), float(np.clip(st * stab, 0.0, 1.0)), sld, ac >= 1.25)


def dory_learner_veto_adjust(qb: float, qs: float, mem: MemoryContext) -> tuple[float, float]:
    """Fixed Wave 13 Learner-1 veto: only penalize EXCESS slippage above normal (>0.14R) and toxic
    negative-expectancy regimes so healthy high-frequency trade flow is never choked!"""
    if mem.regime_trust <= 1e-4 and not mem.regime_shift_detected: return qb, qs
    gt = max(mem.regime_trust, 0.55) if mem.regime_shift_detected else mem.regime_trust
    sh = 0.05 if mem.regime_shift_detected else 0.0
    excess_slip = max(0.0, mem.expected_slippage_r - 0.14)
    sl = min(0.12, excess_slip * 0.30)
    return qb + gt * (0.25 * min(0.0, mem.buy_bias_r) - sl - sh), qs + gt * (0.25 * min(0.0, mem.sell_bias_r) - sl - sh)


@dataclasses.dataclass
class ExitPolicyCfg:
    min_bars_before_exit: int = 3; flip_prob: float = 0.56; flip_gap: float = 0.18
    cut_val_thresh: float = -0.22; profit_val_thresh: float = -0.30; min_lock_r: float = 1.35
    be_trigger_r: float = 1.15; partial_trigger_r: float = 0.0; partial_close_frac: float = 0.0
    trail_start_r: float = 1.65; trail_dist_r: float = 0.75
    runner_trigger_r: float = 1.70; runner_prob: float = 0.38; runner_tp_r: float = 3.50


def build_rust_exit_state_12(p_our, p_opp, p_w, entry_p, pred_vol, unr_r, peak_r, step_k, spr_over_risk) -> np.ndarray:
    return np.array([p_our, p_opp, p_w, p_our - entry_p, pred_vol, float(np.clip(unr_r, -2.0, 6.0)), float(np.clip(peak_r, 0.0, 6.0)), float(np.clip(peak_r - unr_r, 0.0, 6.0)), float(np.clip(step_k / float(HORIZON_BARS), 0.0, 2.0)), float(np.clip(spr_over_risk, 0.0, 1.0)), 0.0, 0.0], dtype=np.float64)


def predict_exit_net_np(net_dict, state12: np.ndarray) -> float:
    x = np.clip((state12 - net_dict["mean"]) / np.maximum(net_dict["std"], 1e-3), -6.0, 6.0)
    h = np.maximum(net_dict["w1"] @ x + net_dict["b1"], 0.0)
    return float(np.clip(float(net_dict["w2"] @ (h * h) + net_dict["b2"] + net_dict["w_skip"] @ x), -3.0, 3.0))


def train_exit_critic_v2(panels, train_probs, ts_limit: int, seed: int) -> dict[str, Any]:
    rng = np.random.default_rng(seed); xs_l, ys_l = [], []
    for sym, d in panels.items():
        if sym not in train_probs: continue
        p_arr = train_probs[sym]; elig = np.flatnonzero(d["ts_exit"] < ts_limit)
        if len(elig) < 100: continue
        pick = rng.choice(elig, size=min(len(elig), 7_500), replace=False)
        o, h, l, c, spr, atr14 = d["o_full"], d["h_full"], d["l_full"], d["c_full"], d["spr_full"], d["atr14_full"]
        st = d["start"]; n_rel = len(p_arr)
        for k in pick:
            ki = int(k); i = st + ki; risk = max(SL_MULT * float(atr14[i]), 1e-9); ent = float(o[i + 1]); sp_ent = float(spr[i + 1])
            side = 1 if p_arr[ki, 0] >= p_arr[ki, 1] else -1; is_long = side > 0
            entry_p = float(p_arr[ki, 0] if is_long else p_arr[ki, 1]); r_end_2x = float(d["lr2"][ki] if is_long else d["sr2"][ki])
            for step_k in (int(rng.integers(2, 8)), int(rng.integers(8, min(18, HORIZON_BARS)))):
                j = i + step_k
                if is_long:
                    if float(np.min(l[i + 1 : j + 1])) <= ent - risk or float(np.max(h[i + 1 : j + 1])) >= ent + (TP_MULT / SL_MULT) * risk: continue
                    unr_r = (float(c[j]) - ent - float(spr[j])) / risk; peak_r = max(unr_r, (float(np.max(h[i + 1 : j + 1])) - ent) / risk)
                    ex_now_2x = ((float(o[j + 1]) - ent) - (sp_ent + float(spr[j + 1]))) / risk
                else:
                    if float(np.max(h[i + 1 : j + 1])) >= ent + risk or float(np.min(l[i + 1 : j + 1])) <= ent - (TP_MULT / SL_MULT) * risk: continue
                    unr_r = (ent - float(c[j]) - float(spr[j])) / risk; peak_r = max(unr_r, (ent - float(np.min(l[i + 1 : j + 1]))) / risk)
                    ex_now_2x = ((ent - float(o[j + 1])) - (sp_ent + float(spr[j + 1]))) / risk
                rj = j - st
                if not (0 <= rj < n_rel): continue
                pb, ps, pw = float(p_arr[rj, 0]), float(p_arr[rj, 1]), float(p_arr[rj, 2])
                p_our, p_opp = (pb, ps) if is_long else (ps, pb)
                pred_vol = float(np.clip(math.exp(float(d["X_full"][j, 13])), 0.1, 6.0))
                xs_l.append(build_rust_exit_state_12(p_our, p_opp, pw, entry_p, pred_vol, unr_r, peak_r, step_k, float(spr[j]) / risk))
                ys_l.append(float(np.clip(r_end_2x - ex_now_2x, -2.5, 2.5)))
    Xa = np.asarray(xs_l, dtype=np.float64); ya = np.asarray(ys_l, dtype=np.float32); mu = Xa.mean(axis=0); sd = np.maximum(Xa.std(axis=0), 1e-3)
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
            loss = (F.smooth_l1_loss(pred, yb, beta=0.35, reduction="none") * (1.0 + 0.25 * ((pred > yb) & (yb < 0.0)).float())).mean()
            opt.zero_grad(); loss.backward(); opt.step()
    return {"feat_dim": EXIT_FEAT_DIM, "hidden_dim": hdim, "mean": mu, "std": sd, "w1": w1.detach().numpy().astype(np.float64), "b1": b1.detach().numpy().astype(np.float64), "w2": w2.detach().numpy().astype(np.float64), "b2": float(b2.detach().item()), "w_skip": ws.detach().numpy().astype(np.float64)}


def simulate_trade_dynamic(d, bar_idx_rel: int, side: int, probs_all, exit_net, cfg: ExitPolicyCfg | None):
    i = d["start"] + bar_idx_rel
    o, h, l, c, spr, atr14, ts_f, hlo = d["o_full"], d["h_full"], d["l_full"], d["c_full"], d["spr_full"], d["atr14_full"], d["ts_full"], d["hlo_full"]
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
            if step_k >= 2 and float(o[j]) >= cur_tp: realized_gross += rem_frac * (float(o[j]) - ent) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk; return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            hs, ht = float(l[j]) <= cur_sl, float(h[j]) >= cur_tp
            if hs and ht: px = cur_tp if hlo[j] > 0 else cur_sl; realized_gross += rem_frac * (px - ent) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk; return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if hs: realized_gross += rem_frac * (cur_sl - ent) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk; return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if ht: realized_gross += rem_frac * (cur_tp - ent) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk; return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
        else:
            if step_k >= 2 and float(o[j]) >= cur_sl: realized_gross += rem_frac * (ent - float(o[j])) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk; return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if step_k >= 2 and float(o[j]) <= cur_tp: realized_gross += rem_frac * (ent - float(o[j])) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk; return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            hs, ht = float(h[j]) >= cur_sl, float(l[j]) <= cur_tp
            if hs and ht: px = cur_tp if hlo[j] < 0 else cur_sl; realized_gross += rem_frac * (ent - px) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk; return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if hs: realized_gross += rem_frac * (ent - cur_sl) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk; return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if ht: realized_gross += rem_frac * (ent - cur_tp) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk; return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
        if j >= last_j: break
        rel_j = j - d["start"]
        if 0 <= rel_j < n_rel:
            pb, ps, pw = float(probs_all[rel_j, 0]), float(probs_all[rel_j, 1]), float(probs_all[rel_j, 2])
            p_our, p_opp = (pb, ps) if is_long else (ps, pb)
        else:
            p_our, p_opp, pw = 0.33, 0.33, 0.34
        unr_r = (((float(c[j]) - ent) if is_long else (ent - float(c[j]))) - float(spr[j])) / risk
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
    def _st(arr):
        w = arr[arr > 0]; ls = arr[arr < 0]
        return 100.0 * len(w) / len(arr), (float(w.mean() / abs(ls.mean())) if (len(w) > 0 and len(ls) > 0) else None), min(float(w.sum() / abs(ls.sum())) if len(ls) > 0 else 99.0, 99.0), float(arr.sum())
    wr1, rr1, pf1, net1 = _st(r1); wr2, rr2, pf2, net2 = _st(r2)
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


def export_wave13_artifacts(teacher, student, exit_net, exit_cfg, operating_cfgs, oos_summary) -> dict[str, Any]:
    student_cpu = student.cpu().eval(); t_tot, t_act = teacher.param_summary()
    rng = np.random.default_rng(1313); sample_x = rng.normal(0.0, 1.0, size=(4, FEAT_DIM)).astype(np.float32)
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

    payload = {
        "version": "nexus-v11-wave13-edge-xl",
        "model_name": f"Talyon-Nexus-v11-Wave13-OmniMTF{t_tot//1_000_000}M-EdgeXL-2.47M",
        "feat_dim": FEAT_DIM, "n_freq": student_cpu.n_freq, "d_model": student_cpu.d_model, "n_loops": student_cpu.n_loops,
        "student_params": n_s_params, "teacher_params": t_tot, "teacher_active_params": t_act,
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
    json_p = OUT_DIR / "nexus_v11_wave13_edge_xl.json"
    json_p.write_text(json.dumps(payload, separators=(",", ":")), encoding="utf-8")
    st_tensors = dict(sd)
    for ek in ("mean", "std", "w1", "b1", "w2", "w_skip"):
        st_tensors[f"exit_value_net.{ek}"] = np.asarray(exit_net[ek], dtype=np.float32)
    st_tensors["exit_value_net.b2"] = np.asarray([exit_net["b2"]], dtype=np.float32)
    st_sz = write_safetensors(OUT_DIR / "nexus_v11_wave13_edge_xl.safetensors", st_tensors, {"architecture": "Talyon-Nexus-v11-Wave13-EdgeXL-2.47M", "params": str(n_s_params), "license": "MIT"})
    gguf_sz = write_gguf_v3(OUT_DIR / "nexus_v11_wave13_edge_xl.gguf", {"general.architecture": "talyon-nexus-v11-edge-xl", "general.name": "Talyon-Nexus-v11-Wave13-EdgeXL-2.47M", "general.license": "MIT", "nexus.feat_dim": FEAT_DIM, "nexus.d_model": student_cpu.d_model, "nexus.n_loops": student_cpu.n_loops}, st_tensors)
    return {"teacher_total_params": t_tot, "teacher_active_params": t_act, "student_params": n_s_params, "sym_err": sym_err, "student_json_kb": round(json_p.stat().st_size / 1024.0, 1), "student_safetensors_kb": round(st_sz / 1024.0, 1), "student_gguf_kb": round(gguf_sz / 1024.0, 1)}


# ------------------------------------------------------------------ 4. 6-TF Loader, 6-Stream Batching & 6-Year Walk-Forward

def load_wave13_markets():
    paths: dict[str, pathlib.Path | None] = {k: None for k in ("m5", "m15", "h1", "h4", "d1", "w1", "macro")}
    for k in paths:
        ev = os.environ.get(f"WAVE13_{k.upper()}_NPZ", "").strip()
        if ev and pathlib.Path(ev).is_file(): paths[k] = pathlib.Path(ev)
    search_roots = [
        pathlib.Path("/kaggle/input"),
        pathlib.Path("/home/jordan/talyon-tick-6tf"),
        pathlib.Path("/home/jordan/talyon-gpu/data/history_30yr"),
        pathlib.Path("build/tick_mtf_dataset"),
    ]
    for root in search_roots:
        if not root.exists(): continue
        for p in root.rglob("*.npz"):
            if not p.is_file(): continue
            nm = p.name
            for tf in ("m5", "m15", "h1", "h4", "d1", "w1"):
                if paths[tf] is None and nm == f"tick_mtf_{tf}.npz": paths[tf] = p
            if paths["h1"] is None and nm == "mega_24markets_h1.npz": paths["h1"] = p
            if paths["m15"] is None and nm == "mega_24markets_m15.npz": paths["m15"] = p
            if paths["macro"] is None and nm == "daily_45markets.npz": paths["macro"] = p

    macro_table = build_global_macro_table(paths["macro"])
    print(f"Loaded 30-Yr Macro ({len(macro_table)} indicators) from: {paths['macro']}", flush=True)
    print("6-Timeframe Archives:", {k: (str(v.name) if v else "fallback") for k, v in paths.items() if k != "macro"}, flush=True)

    tf_loaded: dict[str, dict[str, dict[str, np.ndarray]]] = {tf: {} for tf in ("m5", "m15", "h1", "h4", "d1", "w1")}
    for tf in ("m5", "m15", "h1", "h4", "d1", "w1"):
        if paths[tf] is None: continue
        z = np.load(paths[tf], allow_pickle=False)
        syms = sorted({k.split("__")[0] for k in z.files if "__ts" in k})
        for sym in syms:
            tf_loaded[tf][sym] = {fld: z[f"{sym}__{fld}"] for fld in ("ts", "o", "h", "l", "c", "tick_count", "median_spread", "p95_spread", "tick_cvd", "hl_order", "tick_rv", "vwap_dev") if f"{sym}__{fld}" in z.files}
        z.close()

    panels = {}
    for sym in sorted(tf_loaded["h1"].keys()):
        sym_tfs = {tf: tf_loaded[tf].get(sym) for tf in ("m5", "m15", "h1", "h4", "d1", "w1")}
        panel = build_symbol_omni_panel(sym, sym_tfs, macro_table)
        if panel is not None:
            panels[sym] = panel
            avail = "".join([t[0].upper() if sym_tfs[t] is not None else "." for t in ("m5", "m15", "h1", "h4", "d1", "w1")])
            print(f"  [{sym:7s}] H1={len(panel['ts']):6,d} | 6TF={avail} | hl_order={'YES' if np.any(panel['hlo_full'] != 0) else 'NO '} | med_2x_spr_r={float(np.median(panel['spr2x_r'])):.4f}", flush=True)
    del tf_loaded; gc.collect()
    enrich_cross_asset_synchronous(panels)
    return panels


def _is_liquid_session(sym: str, ts_val: int) -> bool:
    if sym in CRYPTO_SYMS: return True
    return ((ts_val // 3600) % 24) not in (21, 22, 23, 0)


_OFFS_CACHE: dict[int, np.ndarray] = {
    L: np.arange(-L + 1, 1, dtype=np.int64) for L in (M5_LEN, M15_LEN, H1_LEN, H4_LEN, D1_LEN, W1_LEN)
}


def _build_flat_6tf_store(stream_pack: list[dict[str, Any]]) -> dict[str, Any]:
    """Pack all symbols' 6 timeframe streams into 6 single contiguous zero-padded arrays so gathering
    ANY cross-symbol batch of size B is 6 pure vectorized fancy-index ops (zero Python symbol loop, ~10x faster!)."""
    store: dict[str, Any] = {}
    for tf, L, ch in (("m5", M5_LEN, M5_CH), ("m15", M15_LEN, M15_CH), ("h1", H1_LEN, H1_CH), ("h4", H4_LEN, H4_CH), ("d1", D1_LEN, D1_CH), ("w1", W1_LEN, W1_CH)):
        chunks = [np.zeros((L, ch), dtype=np.float32)]
        offs = []
        cursor = L
        for sp in stream_pack:
            chunks.append(np.zeros((L, ch), dtype=np.float32))
            cursor += L
            offs.append(cursor)
            arr = sp[f"{tf}_stream"]
            chunks.append(arr)
            cursor += len(arr)
        store[tf] = np.ascontiguousarray(np.concatenate(chunks, axis=0))
        store[f"{tf}_offs"] = np.array(offs, dtype=np.int64)
    return store


def _compute_flat_gei(store: dict[str, Any], stream_pack: list[dict[str, Any]], sym_ids: np.ndarray, abs_idxs: np.ndarray) -> dict[str, np.ndarray]:
    N = len(abs_idxs)
    gei = {}
    for tf, L in (("m5", M5_LEN), ("m15", M15_LEN), ("h1", H1_LEN), ("h4", H4_LEN), ("d1", D1_LEN), ("w1", W1_LEN)):
        out = np.full(N, L - 1, dtype=np.int64)
        offs = store[f"{tf}_offs"]
        for s_id in np.unique(sym_ids):
            mask = sym_ids == s_id; bi = abs_idxs[mask]
            ei = bi if tf == "h1" else stream_pack[int(s_id)][f"{tf}_idx"][bi].astype(np.int64)
            valid = (ei >= 0) & (ei < len(stream_pack[int(s_id)][f"{tf}_stream"]))
            g = np.full(len(bi), L - 1, dtype=np.int64)
            g[valid] = offs[int(s_id)] + ei[valid]
            out[mask] = g
        gei[tf] = out
    return gei


def _gather_flat_6tf(store: dict[str, Any], gei: dict[str, np.ndarray], idx: np.ndarray):
    return (
        torch.from_numpy(store["m5"][gei["m5"][idx][:, None] + _OFFS_CACHE[M5_LEN][None, :]]),
        torch.from_numpy(store["m15"][gei["m15"][idx][:, None] + _OFFS_CACHE[M15_LEN][None, :]]),
        torch.from_numpy(store["h1"][gei["h1"][idx][:, None] + _OFFS_CACHE[H1_LEN][None, :]]),
        torch.from_numpy(store["h4"][gei["h4"][idx][:, None] + _OFFS_CACHE[H4_LEN][None, :]]),
        torch.from_numpy(store["d1"][gei["d1"][idx][:, None] + _OFFS_CACHE[D1_LEN][None, :]]),
        torch.from_numpy(store["w1"][gei["w1"][idx][:, None] + _OFFS_CACHE[W1_LEN][None, :]]),
    )


def _gather_6tf_batch(stream_pack, sym_ids, abs_idxs):
    B = len(abs_idxs)
    b_m5 = np.zeros((B, M5_LEN, M5_CH), dtype=np.float32); b_m15 = np.zeros((B, M15_LEN, M15_CH), dtype=np.float32)
    b_h1 = np.zeros((B, H1_LEN, H1_CH), dtype=np.float32); b_h4 = np.zeros((B, H4_LEN, H4_CH), dtype=np.float32)
    b_d1 = np.zeros((B, D1_LEN, D1_CH), dtype=np.float32); b_w1 = np.zeros((B, W1_LEN, W1_CH), dtype=np.float32)
    for s_id in np.unique(sym_ids):
        mask = sym_ids == s_id; bi = abs_idxs[mask]; sp = stream_pack[int(s_id)]
        b_m5[mask] = _gather_window_1d(sp["m5_stream"], sp["m5_idx"][bi], M5_LEN)
        b_m15[mask] = _gather_window_1d(sp["m15_stream"], sp["m15_idx"][bi], M15_LEN)
        b_h1[mask] = _gather_window_1d(sp["h1_stream"], bi, H1_LEN)
        b_h4[mask] = _gather_window_1d(sp["h4_stream"], sp["h4_idx"][bi], H4_LEN)
        b_d1[mask] = _gather_window_1d(sp["d1_stream"], sp["d1_idx"][bi], D1_LEN)
        b_w1[mask] = _gather_window_1d(sp["w1_stream"], sp["w1_idx"][bi], W1_LEN)
    return tuple(torch.from_numpy(a) for a in (b_m5, b_m15, b_h1, b_h4, b_d1, b_w1))


def _update_ema(ema_model: nn.Module, model: nn.Module, decay: float = 0.990) -> None:
    src = model.module if isinstance(model, nn.DataParallel) else model
    with torch.no_grad():
        for p_e, p in zip(ema_model.parameters(), src.parameters()):
            p_e.mul_(decay).add_(p, alpha=1.0 - decay)


def fit_fold_models(panels, ts_train_end: int, seed: int):
    sym_list = sorted(panels.keys()); stream_pack = [panels[s] for s in sym_list]
    X_l, S_l, sid_l, abs_l, ts_l, tsex_l, lr2_l, sr2_l, lmfe_l, lmae_l, smfe_l, smae_l, lr12_l, sr12_l = [], [], [], [], [], [], [], [], [], [], [], [], [], []
    for s_id, sym in enumerate(sym_list):
        d = panels[sym]; hr = (d["ts"] // 3600) % 24
        liq = np.ones(len(hr), dtype=bool) if sym in CRYPTO_SYMS else (~np.isin(hr, [21, 22, 23, 0]))
        idxs = np.flatnonzero((d["ts_exit"] < ts_train_end) & liq & (d["spr2x_r"] <= 0.24) & (d["spr_spike"] <= 2.25))
        if len(idxs) < 250: continue
        X_l.append(d["X"][idxs]); S_l.append(d["sess"][idxs])
        sid_l.append(np.full(len(idxs), s_id, dtype=np.int32)); abs_l.append((idxs + d["start"]).astype(np.int64))
        ts_l.append(d["ts"][idxs]); tsex_l.append(d["ts_exit"][idxs])
        lr2_l.append(d["lr2"][idxs]); sr2_l.append(d["sr2"][idxs])
        lmfe_l.append(d["lmfe"][idxs]); lmae_l.append(d["lmae"][idxs]); smfe_l.append(d["smfe"][idxs]); smae_l.append(d["smae"][idxs])
        lr12_l.append(d["lr12"][idxs]); sr12_l.append(d["sr12"][idxs])

    X_tr = np.concatenate(X_l); S_tr = np.concatenate(S_l); sid_tr = np.concatenate(sid_l); abs_tr = np.concatenate(abs_l)
    flat_store = _build_flat_6tf_store(stream_pack)
    flat_gei = _compute_flat_gei(flat_store, stream_pack, sid_tr, abs_tr)
    ts_tr = np.concatenate(ts_l); tsex_tr = np.concatenate(tsex_l)
    lr2_tr = np.clip(np.concatenate(lr2_l), -1.8, 2.6).astype(np.float32); sr2_tr = np.clip(np.concatenate(sr2_l), -1.8, 2.6).astype(np.float32)
    lmfe_tr = np.concatenate(lmfe_l); smfe_tr = np.concatenate(smfe_l)
    mm_tr = np.column_stack([lmfe_tr, np.concatenate(lmae_l), smfe_tr, np.concatenate(smae_l)]).astype(np.float32)
    r12_tr = np.column_stack([np.concatenate(lr12_l), np.concatenate(sr12_l)]).astype(np.float32)

    ts_cut = int(np.quantile(ts_tr, 0.88))
    inner_tr_idx = np.flatnonzero(tsex_tr < ts_cut - 72 * 3600)
    inner_va_idx = np.flatnonzero(ts_tr >= ts_cut)
    if len(inner_tr_idx) < 5_000 or len(inner_va_idx) < 1_000:
        inner_tr_idx = np.arange(len(X_tr)); inner_va_idx = np.arange(max(0, len(X_tr) - 2000), len(X_tr))

    # 1. Train Omni-MTF Foundation Model with Purged-Val Early Stopping (TPU v5e-8 BF16 / GPU T4x2 / RTX Ada!)
    torch.manual_seed(seed)
    sc_cfg = SCALE_CONFIGS.get(WAVE13_SCALE, SCALE_CONFIGS["kaggle"])
    base_teacher = NexusV13OmniMTF380M(**sc_cfg, use_ckpt=(not USE_XLA)).to(DEVICE)
    ema_teacher = copy.deepcopy(base_teacher).eval()
    teacher = nn.DataParallel(base_teacher) if N_GPUS >= 2 else base_teacher
    opt = torch.optim.AdamW(base_teacher.parameters(), lr=(3.2e-4 if WAVE13_SCALE == "ada" else 2.5e-4), weight_decay=3.5e-2, betas=(0.9, 0.98), foreach=(not USE_XLA))

    has_accel = torch.cuda.is_available() or USE_XLA
    vram_gb = (torch.cuda.get_device_properties(0).total_memory / (1024 ** 3)) if torch.cuda.is_available() else 0.0
    epochs = 4 if has_accel else 1
    if USE_XLA: bs, grad_accum = 64, 8
    elif N_GPUS >= 2: bs, grad_accum = 64, 8
    elif torch.cuda.is_available() and WAVE13_SCALE == "ada": bs, grad_accum = 192, 3
    elif torch.cuda.is_available() and vram_gb <= 10.5: bs, grad_accum = 16, 32
    elif torch.cuda.is_available(): bs, grad_accum = 32, 16
    else: bs, grad_accum = 16, 8
    per_ep_cap = (96_000 if WAVE13_SCALE == "ada" else 180_000) if has_accel else 8_000
    total_steps = epochs * max(1, (min(len(inner_tr_idx), per_ep_cap) // bs) // grad_accum)
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=(4.2e-4 if WAVE13_SCALE == "ada" else 3.5e-4), total_steps=total_steps + 10, pct_start=0.20)
    use_scaler = USE_AMP and (not USE_BF16_CUDA)
    scaler = torch.amp.GradScaler("cuda", enabled=use_scaler)

    Q_np = np.column_stack([lr2_tr, sr2_tr]).astype(np.float32)
    Y_np = np.where((lr2_tr > 0.25) & (lr2_tr > sr2_tr + 0.15), 0, np.where((sr2_tr > 0.25) & (sr2_tr > lr2_tr + 0.15), 1, 2)).astype(np.int64)
    rng_t = np.random.default_rng(seed)
    va_eval_idx = inner_va_idx if len(inner_va_idx) <= 16_000 else rng_t.choice(inner_va_idx, size=16_000, replace=False)
    best_val_loss = 1e9; best_ep = 1; best_ema_sd = None; best_va_q_nn = None
    t_eval_bs = 256 if (WAVE13_SCALE == "ada" and torch.cuda.is_available()) else (128 if (USE_XLA or N_GPUS >= 2) else 64)

    for ep in range(1, epochs + 1):
        ep_t0 = time.time()
        teacher.train(); perm = inner_tr_idx[rng_t.permutation(len(inner_tr_idx))[: min(len(inner_tr_idx), per_ep_cap)]]
        opt.zero_grad(set_to_none=True); acc_c = 0
        for i in range(0, len(perm), bs):
            idx = perm[i : i + bs]
            if len(idx) < (bs if USE_XLA else 16): continue
            flip = rng_t.random(len(idx)) < 0.5
            xb_np = X_tr[idx].copy() + rng_t.normal(0.0, 0.025, size=(len(idx), FEAT_DIM)).astype(np.float32)
            ss_np = S_tr[idx].copy()
            s5, s15, sh1, sh4, sd1, sw1 = _gather_flat_6tf(flat_store, flat_gei, idx)
            qb_np = Q_np[idx].copy(); mmb_np = mm_tr[idx].copy(); r12_np = r12_tr[idx].copy(); yb_np = Y_np[idx].copy()
            if np.any(flip):
                fm = torch.from_numpy(flip)
                xb_np[flip] *= SIGN_MASK_72
                s5[fm] *= torch.from_numpy(RAW_SIGN_12); s15[fm] *= torch.from_numpy(RAW_SIGN_12)
                sh1[fm] *= torch.from_numpy(RAW_SIGN_14); sh4[fm] *= torch.from_numpy(RAW_SIGN_12)
                sd1[fm] *= torch.from_numpy(RAW_SIGN_14); sw1[fm] *= torch.from_numpy(RAW_SIGN_12)
                qb_np[flip] = qb_np[flip][:, [1, 0]]; mmb_np[flip] = mmb_np[flip][:, [2, 3, 0, 1]]
                r12_np[flip] = r12_np[flip][:, [1, 0]]
                yb_f = yb_np[flip]; yb_np[flip] = np.where(yb_f == 0, 1, np.where(yb_f == 1, 0, 2))
            xb = torch.from_numpy(xb_np).to(DEVICE, non_blocking=True); ssb = torch.from_numpy(ss_np).to(DEVICE, non_blocking=True)
            s5, s15, sh1, sh4, sd1, sw1 = [t.to(DEVICE, non_blocking=True) for t in (s5, s15, sh1, sh4, sd1, sw1)]
            qb = torch.from_numpy(qb_np).to(DEVICE, non_blocking=True); mmb = torch.from_numpy(mmb_np).to(DEVICE, non_blocking=True)
            r12b = torch.from_numpy(r12_np).to(DEVICE, non_blocking=True); yb = torch.from_numpy(yb_np).to(DEVICE, non_blocking=True)
            with _autocast_ctx():
                lf, qf, mmf, r12f, lm, qm, lb_loss = base_teacher.forward_single(xb, ssb, s5, s15, sh1, sh4, sd1, sw1) if N_GPUS < 2 else teacher(xb, ssb, s5, s15, sh1, sh4, sd1, sw1)
                q_mean_f = qf.mean(dim=-1); q_mean_m = qm.mean(dim=-1)
                loss = (
                    1.25 * F.smooth_l1_loss(q_mean_f, qb, beta=0.45) + 0.75 * pinball_quantile_loss(qf, qb)
                    + 0.20 * F.smooth_l1_loss(mmf, mmb, beta=0.50) + 0.15 * F.smooth_l1_loss(r12f, r12b, beta=0.45)
                    + 0.45 * F.cross_entropy(lf, yb, label_smoothing=0.04)
                    + 0.25 * F.smooth_l1_loss(q_mean_m, q_mean_f.detach(), beta=0.45)
                    + 0.15 * F.kl_div(F.log_softmax(lm, dim=-1), F.softmax(lf.detach(), dim=-1), reduction="batchmean")
                    + 0.015 * lb_loss.mean()
                ) / float(grad_accum)
            if use_scaler: scaler.scale(loss).backward()
            else: loss.backward()
            acc_c += 1
            if acc_c >= grad_accum:
                if use_scaler: scaler.unscale_(opt); torch.nn.utils.clip_grad_norm_(base_teacher.parameters(), 1.0); scaler.step(opt); scaler.update()
                else: torch.nn.utils.clip_grad_norm_(base_teacher.parameters(), 1.0); opt.step()
                opt.zero_grad(set_to_none=True); acc_c = 0
                sched.step(); _update_ema(ema_teacher, teacher, decay=0.990); _xla_sync()

        ema_teacher.eval(); va_preds = []
        with torch.no_grad():
            for i in range(0, len(va_eval_idx), t_eval_bs):
                sub = va_eval_idx[i : i + t_eval_bs]; nr = len(sub)
                xb_np = X_tr[sub]; ss_np = S_tr[sub]
                s5, s15, sh1, sh4, sd1, sw1 = _gather_flat_6tf(flat_store, flat_gei, sub)
                if USE_XLA and nr < t_eval_bs:
                    pn = t_eval_bs - nr
                    xb_np = np.concatenate([xb_np, np.zeros((pn, FEAT_DIM), np.float32)], 0); ss_np = np.concatenate([ss_np, np.zeros((pn, SESS_DIM), np.float32)], 0)
                    s5 = torch.cat([s5, torch.zeros((pn, M5_LEN, M5_CH))], 0); s15 = torch.cat([s15, torch.zeros((pn, M15_LEN, M15_CH))], 0)
                    sh1 = torch.cat([sh1, torch.zeros((pn, H1_LEN, H1_CH))], 0); sh4 = torch.cat([sh4, torch.zeros((pn, H4_LEN, H4_CH))], 0)
                    sd1 = torch.cat([sd1, torch.zeros((pn, D1_LEN, D1_CH))], 0); sw1 = torch.cat([sw1, torch.zeros((pn, W1_LEN, W1_CH))], 0)
                with _autocast_ctx():
                    _, qf, _, _, _, _, _ = ema_teacher(torch.from_numpy(xb_np).to(DEVICE), torch.from_numpy(ss_np).to(DEVICE), s5.to(DEVICE), s15.to(DEVICE), sh1.to(DEVICE), sh4.to(DEVICE), sd1.to(DEVICE), sw1.to(DEVICE))
                _xla_sync(); va_preds.append(qf[:nr].float().mean(dim=-1).cpu().numpy())
        va_q_nn = np.vstack(va_preds)
        va_loss = float(F.smooth_l1_loss(torch.from_numpy(va_q_nn), torch.from_numpy(Q_np[va_eval_idx]), beta=0.45).item())
        print(f"    [Ep {ep}/{epochs}] val_huber={va_loss:.4f} | {time.time()-ep_t0:.1f}s", flush=True)
        if va_loss < best_val_loss:
            best_val_loss = va_loss; best_ep = ep; best_va_q_nn = va_q_nn
            best_ema_sd = {k: v.detach().cpu().clone() for k, v in ema_teacher.state_dict().items()}

    if best_ema_sd is not None: ema_teacher.load_state_dict(best_ema_sd)
    del teacher, base_teacher; teacher = ema_teacher.eval()
    if torch.cuda.is_available(): torch.cuda.empty_cache()

    rng_g = np.random.default_rng(seed + 101); w_nn_opt = 0.40
    if best_va_q_nn is not None and len(inner_tr_idx) >= 5_000:
        p_cap = min(len(inner_tr_idx), 160_000)
        p_idx = rng_g.choice(inner_tr_idx, size=p_cap, replace=False) if len(inner_tr_idx) > p_cap else inner_tr_idx
        Xp = np.vstack([X_tr[p_idx], X_tr[p_idx] * SIGN_MASK_72]); yp = np.concatenate([lr2_tr[p_idx], sr2_tr[p_idx]])
        proxy_gb = lgb.LGBMRegressor(objective="huber", alpha=0.5, max_depth=6, num_leaves=31, n_estimators=220, learning_rate=0.04, min_child_samples=110, subsample=0.8, colsample_bytree=0.72, reg_lambda=8.0, random_state=seed + 77, n_jobs=-1, verbose=-1) if HAS_LGB else HistGradientBoostingRegressor(max_depth=6, max_leaf_nodes=31, max_iter=180, learning_rate=0.04, l2_regularization=8.0, random_state=seed + 77)
        proxy_gb.fit(Xp, yp)
        va_q_gb = np.column_stack([proxy_gb.predict(X_tr[va_eval_idx]), proxy_gb.predict(X_tr[va_eval_idx] * SIGN_MASK_72)]).astype(np.float32)
        va_true_t = torch.from_numpy(Q_np[va_eval_idx]); best_bl = 1e9
        for cand_w in (0.20, 0.30, 0.40, 0.50, 0.60):
            bl_loss = float(F.smooth_l1_loss(torch.from_numpy(cand_w * best_va_q_nn + (1.0 - cand_w) * va_q_gb), va_true_t, beta=0.45).item())
            if bl_loss < best_bl: best_bl = bl_loss; w_nn_opt = cand_w
        del proxy_gb
    print(f"    [ValGate] best_ep={best_ep}/{epochs} | val_huber={best_val_loss:.4f} | adaptive w_nn={w_nn_opt:.2f}", flush=True)

    # 2. Multi-Family GBDT Stack
    cap_g = min(len(X_tr), 260_000)
    g_idx = rng_g.choice(len(X_tr), size=cap_g, replace=False) if len(X_tr) > cap_g else np.arange(len(X_tr))
    Xg = np.vstack([X_tr[g_idx], X_tr[g_idx] * SIGN_MASK_72]); yg = np.concatenate([lr2_tr[g_idx], sr2_tr[g_idx]]); ymfe = np.concatenate([lmfe_tr[g_idx], smfe_tr[g_idx]])
    q_models = []
    for k, (md, nl, ne, lr) in enumerate([(4, 15, 220, 0.048), (6, 31, 250, 0.038), (8, 55, 220, 0.032), (10, 95, 200, 0.026)]):
        mdl = lgb.LGBMRegressor(objective="huber", alpha=0.5, max_depth=md, num_leaves=nl, n_estimators=ne, learning_rate=lr, min_child_samples=100, subsample=0.8, colsample_bytree=0.72, reg_lambda=8.0, random_state=seed + 30 * k, n_jobs=-1, verbose=-1) if HAS_LGB else HistGradientBoostingRegressor(max_depth=md, max_leaf_nodes=nl, max_iter=170, learning_rate=lr, l2_regularization=8.0, random_state=seed + 30 * k)
        mdl.fit(Xg, yg); q_models.append(mdl)
    hgb = HistGradientBoostingRegressor(max_depth=7, max_leaf_nodes=47, max_iter=200, learning_rate=0.04, l2_regularization=10.0, random_state=seed + 299)
    hgb.fit(Xg, yg); q_models.append(hgb)
    if HAS_LGB:
        lgb_cvar = lgb.LGBMRegressor(objective="quantile", alpha=0.18, max_depth=6, num_leaves=31, n_estimators=200, learning_rate=0.04, min_child_samples=140, subsample=0.8, colsample_bytree=0.72, reg_lambda=8.0, random_state=seed + 311, n_jobs=-1, verbose=-1); lgb_cvar.fit(Xg, yg)
        lgb_mfe = lgb.LGBMRegressor(objective="huber", alpha=0.6, max_depth=6, num_leaves=31, n_estimators=200, learning_rate=0.04, min_child_samples=140, subsample=0.8, colsample_bytree=0.72, reg_lambda=8.0, random_state=seed + 312, n_jobs=-1, verbose=-1); lgb_mfe.fit(Xg, ymfe)
    else:
        lgb_cvar = lgb_mfe = None
    gbdt_bundle = {"q_models": q_models, "cvar": lgb_cvar, "mfe": lgb_mfe, "w_nn": w_nn_opt}

    # 3. Distill Model-Souped 2.47M Pure-Rust `NexusV11EdgeXLStudent`
    cap_d = min(len(X_tr), (140_000 if WAVE13_SCALE == "ada" else 220_000) if has_accel else 40_000)
    d_idx = rng_g.choice(len(X_tr), size=cap_d, replace=False) if len(X_tr) > cap_d else np.arange(len(X_tr))
    X_dist = X_tr[d_idx]; S_dist = S_tr[d_idx]
    t_logits_l, t_q_l, t_cvar_l, t_mfe_l = [], [], [], []
    with torch.no_grad():
        for i in range(0, len(X_dist), t_eval_bs):
            sub_d = d_idx[i : i + t_eval_bs]; nr = len(sub_d); xb_np = X_dist[i : i + nr]; ss_np = S_dist[i : i + nr]
            s5, s15, sh1, sh4, sd1, sw1 = _gather_flat_6tf(flat_store, flat_gei, sub_d)
            if USE_XLA and nr < t_eval_bs:
                pn = t_eval_bs - nr
                xb_np = np.concatenate([xb_np, np.zeros((pn, FEAT_DIM), np.float32)], 0); ss_np = np.concatenate([ss_np, np.zeros((pn, SESS_DIM), np.float32)], 0)
                s5 = torch.cat([s5, torch.zeros((pn, M5_LEN, M5_CH))], 0); s15 = torch.cat([s15, torch.zeros((pn, M15_LEN, M15_CH))], 0)
                sh1 = torch.cat([sh1, torch.zeros((pn, H1_LEN, H1_CH))], 0); sh4 = torch.cat([sh4, torch.zeros((pn, H4_LEN, H4_CH))], 0)
                sd1 = torch.cat([sd1, torch.zeros((pn, D1_LEN, D1_CH))], 0); sw1 = torch.cat([sw1, torch.zeros((pn, W1_LEN, W1_CH))], 0)
            with _autocast_ctx():
                lf, qf, mmf, _, _, _, _ = teacher(torch.from_numpy(xb_np).to(DEVICE), torch.from_numpy(ss_np).to(DEVICE), s5.to(DEVICE), s15.to(DEVICE), sh1.to(DEVICE), sh4.to(DEVICE), sd1.to(DEVICE), sw1.to(DEVICE))
            _xla_sync()
            t_logits_l.append(lf[:nr].float().cpu().numpy()); t_q_l.append(qf[:nr].float().mean(dim=-1).cpu().numpy())
            t_cvar_l.append((0.5 * (qf[:nr, :, 0] + qf[:nr, :, 1])).float().cpu().numpy()); t_mfe_l.append(mmf[:nr, [0, 2]].float().cpu().numpy())
    t_logits = np.vstack(t_logits_l); t_q_nn = np.vstack(t_q_l); t_cvar_nn = np.vstack(t_cvar_l); t_mfe_nn = np.vstack(t_mfe_l)

    X_df = X_dist * SIGN_MASK_72
    g_qb = np.mean([m.predict(X_dist) for m in q_models], axis=0); g_qs = np.mean([m.predict(X_df) for m in q_models], axis=0)
    t_q_ens = (w_nn_opt * t_q_nn + (1.0 - w_nn_opt) * np.column_stack([g_qb, g_qs])).astype(np.float32)
    t_cvar = (0.50 * t_cvar_nn + 0.50 * np.column_stack([lgb_cvar.predict(X_dist), lgb_cvar.predict(X_df)])).astype(np.float32) if lgb_cvar is not None else t_cvar_nn.astype(np.float32)
    t_mfe = (0.50 * t_mfe_nn + 0.50 * np.column_stack([lgb_mfe.predict(X_dist), lgb_mfe.predict(X_df)])).astype(np.float32) if lgb_mfe is not None else t_mfe_nn.astype(np.float32)
    t_probs_soft = torch.softmax(torch.from_numpy(t_logits) / 1.15, dim=-1).numpy().astype(np.float32)

    torch.manual_seed(seed + 505)
    base_init = NexusV11EdgeXLStudent(feat_dim=FEAT_DIM, n_freq=8, d_model=512, n_loops=6).to(DEVICE)
    soup_states = []; n_soup = 2 if has_accel else 1; s_epochs = 10 if has_accel else 4; s_bs = 2048
    # Strict purged internal-val early stopping for student distillation (uses the same 72h-purged va_eval_idx!)
    va_x_s = torch.from_numpy(X_tr[va_eval_idx]); va_q_s = torch.from_numpy(Q_np[va_eval_idx])
    for sp_k in range(n_soup):
        student = copy.deepcopy(base_init); ema_student = copy.deepcopy(student).eval()
        opt_s = torch.optim.AdamW(student.parameters(), lr=1.1e-3 * (0.95 ** sp_k), weight_decay=5e-3)
        sched_s = torch.optim.lr_scheduler.CosineAnnealingLR(opt_s, T_max=s_epochs, eta_min=8e-5)
        scaler_s = torch.amp.GradScaler("cuda", enabled=use_scaler)
        rng_s = np.random.default_rng(seed + 606 + 77 * sp_k)
        best_sv = 1e9; best_ssd = None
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
                xb = torch.from_numpy(xb_np).to(DEVICE, non_blocking=True)
                for a_m, b_m in ((42, 48), (48, 58), (58, 66), (66, 70)):
                    xb[:, a_m:b_m] = xb[:, a_m:b_m] * (1.0 - torch.from_numpy((rng_s.random((len(idx), 1)) < 0.25).astype(np.float32)).to(DEVICE))
                opt_s.zero_grad(set_to_none=True)
                with _autocast_ctx():
                    sl, sq, scv, smf = student._one(xb)
                    loss_s = (
                        1.20 * F.smooth_l1_loss(sq, torch.from_numpy(qd_np).to(DEVICE), beta=0.30)
                        + 0.35 * F.smooth_l1_loss(sq, torch.from_numpy(qt_np).to(DEVICE), beta=0.45)
                        + 0.55 * F.kl_div(F.log_softmax(sl, dim=-1), torch.from_numpy(pd_np).to(DEVICE), reduction="batchmean")
                        + 0.25 * F.smooth_l1_loss(scv, torch.from_numpy(cv_np).to(DEVICE), beta=0.40)
                        + 0.20 * F.smooth_l1_loss(smf, torch.from_numpy(mf_np).to(DEVICE), beta=0.50)
                    )
                if use_scaler: scaler_s.scale(loss_s).backward(); scaler_s.unscale_(opt_s); torch.nn.utils.clip_grad_norm_(student.parameters(), 1.0); scaler_s.step(opt_s); scaler_s.update()
                else: loss_s.backward(); torch.nn.utils.clip_grad_norm_(student.parameters(), 1.0); opt_s.step()
                _update_ema(ema_student, student, decay=0.988); _xla_sync()
            sched_s.step()
            ema_student.eval()
            with torch.no_grad():
                svp = []
                for vi in range(0, len(va_x_s), 4096):
                    vnr = min(4096, len(va_x_s) - vi); vxb = va_x_s[vi : vi + vnr]
                    if USE_XLA and vnr < 4096: vxb = torch.cat([vxb, torch.zeros((4096 - vnr, FEAT_DIM))], 0)
                    with _autocast_ctx(): _, vsq, _, _ = ema_student(vxb.to(DEVICE))
                    _xla_sync(); svp.append(vsq[:vnr].float().cpu())
                sv_loss = float(F.smooth_l1_loss(torch.cat(svp, dim=0), va_q_s, beta=0.45).item())
                if sv_loss < best_sv:
                    best_sv = sv_loss
                    best_ssd = {k: v.detach().cpu().clone() for k, v in ema_student.state_dict().items()}
        soup_states.append(best_ssd if best_ssd is not None else {k: v.detach().cpu().clone() for k, v in ema_student.state_dict().items()})
        del student, ema_student

    avg_sd = {k: (sum(st[k] for st in soup_states) / float(len(soup_states)) if soup_states[0][k].is_floating_point() else soup_states[0][k]) for k in soup_states[0]}
    student = base_init; student.load_state_dict(avg_sd); student = student.to(DEVICE).eval()

    train_probs: dict[str, np.ndarray] = {}; s_eval_bs = 4096
    with torch.no_grad():
        for sym, d in panels.items():
            X_s = d["X"]; ps_l = []
            for i in range(0, len(X_s), s_eval_bs):
                nr = min(s_eval_bs, len(X_s) - i); xb_np = X_s[i : i + nr]
                if USE_XLA and nr < s_eval_bs: xb_np = np.concatenate([xb_np, np.zeros((s_eval_bs - nr, FEAT_DIM), np.float32)], 0)
                with _autocast_ctx(): sl, _, _, _ = student(torch.from_numpy(xb_np).to(DEVICE))
                _xla_sync(); ps_l.append(F.softmax(sl[:nr].float(), dim=-1).cpu().numpy())
            train_probs[sym] = np.vstack(ps_l)

    exit_net = train_exit_critic_v2(panels, train_probs, ts_train_end, seed + 707)
    return teacher, gbdt_bundle, student, exit_net, train_probs


def score_subset(panels, idxs_by_sym, teacher, gbdt_bundle, student, probs_full_by_sym, use_student_only: bool = False):
    out = {}; teacher.eval(); student.eval()
    q_models = gbdt_bundle["q_models"]; w_nn = float(gbdt_bundle.get("w_nn", 0.40))
    s_eval_bs = 4096; t_eval_bs = 256 if (WAVE13_SCALE == "ada" and torch.cuda.is_available()) else (128 if (USE_XLA or N_GPUS >= 2) else 64)
    for sym, idxs in idxs_by_sym.items():
        if len(idxs) == 0: continue
        d = panels[sym]; probs_full = probs_full_by_sym[sym]; X_sub = d["X"][idxs]; S_sub = d["sess"][idxs]
        if use_student_only:
            with torch.no_grad():
                ql = []
                for i in range(0, len(X_sub), s_eval_bs):
                    nr = min(s_eval_bs, len(X_sub) - i); xb_np = X_sub[i : i + nr]
                    if USE_XLA and nr < s_eval_bs: xb_np = np.concatenate([xb_np, np.zeros((s_eval_bs - nr, FEAT_DIM), np.float32)], 0)
                    with _autocast_ctx(): _, sq, _, _ = student(torch.from_numpy(xb_np).to(DEVICE))
                    _xla_sync(); ql.append(sq[:nr].float().cpu().numpy())
                q_ens = np.vstack(ql)
            out[sym] = {"q": q_ens, "std": np.zeros_like(q_ens), "agree": np.ones(len(idxs), dtype=bool), "probs_full": probs_full}
        else:
            abs_i = (idxs + d["start"]).astype(np.int64); sids = np.zeros(len(idxs), dtype=np.int32); sp = [d]
            with torch.no_grad():
                q6_l, q3_l = [], []
                for i in range(0, len(X_sub), t_eval_bs):
                    nr = min(t_eval_bs, len(X_sub) - i); xb_np = X_sub[i : i + nr]; ss_np = S_sub[i : i + nr]
                    s5, s15, sh1, sh4, sd1, sw1 = _gather_6tf_batch(sp, sids[i : i + nr], abs_i[i : i + nr])
                    if USE_XLA and nr < t_eval_bs:
                        pn = t_eval_bs - nr
                        xb_np = np.concatenate([xb_np, np.zeros((pn, FEAT_DIM), np.float32)], 0); ss_np = np.concatenate([ss_np, np.zeros((pn, SESS_DIM), np.float32)], 0)
                        s5 = torch.cat([s5, torch.zeros((pn, M5_LEN, M5_CH))], 0); s15 = torch.cat([s15, torch.zeros((pn, M15_LEN, M15_CH))], 0)
                        sh1 = torch.cat([sh1, torch.zeros((pn, H1_LEN, H1_CH))], 0); sh4 = torch.cat([sh4, torch.zeros((pn, H4_LEN, H4_CH))], 0)
                        sd1 = torch.cat([sd1, torch.zeros((pn, D1_LEN, D1_CH))], 0); sw1 = torch.cat([sw1, torch.zeros((pn, W1_LEN, W1_CH))], 0)
                    with _autocast_ctx():
                        _, qf, _, _, _, qm, _ = teacher(torch.from_numpy(xb_np).to(DEVICE), torch.from_numpy(ss_np).to(DEVICE), s5.to(DEVICE), s15.to(DEVICE), sh1.to(DEVICE), sh4.to(DEVICE), sd1.to(DEVICE), sw1.to(DEVICE))
                    _xla_sync(); q6_l.append(qf[:nr].float().mean(dim=-1).cpu().numpy()); q3_l.append(qm[:nr].float().mean(dim=-1).cpu().numpy())
                q_nn = np.vstack(q6_l); q_mid = np.vstack(q3_l)
            X_sf = X_sub * SIGN_MASK_72
            gb_all = np.stack([m.predict(X_sub) for m in q_models], axis=0); gs_all = np.stack([m.predict(X_sf) for m in q_models], axis=0)
            q_gb = np.column_stack([gb_all.mean(axis=0), gs_all.mean(axis=0)]).astype(np.float32)
            q_ens = (w_nn * q_nn + (1.0 - w_nn) * q_gb).astype(np.float32)
            q_std = np.column_stack([np.vstack([gb_all, q_nn[:, 0][None, :]]).std(axis=0), np.vstack([gs_all, q_nn[:, 1][None, :]]).std(axis=0)]).astype(np.float32)
            agree = (np.argmax(q_mid, axis=1) == np.argmax(q_nn, axis=1))
            out[sym] = {"q": q_ens, "std": q_std, "agree": agree, "probs_full": probs_full}
    return out


def _eval_stream_fast(panels, stream_scores, idxs_by_sym, edge_thr, max_2x_spr_r, unc_pen, require_loop_agree, use_session_gate, exit_net, exit_cfg, span_years=1.0, pre_events=None):
    events = pre_events if pre_events is not None else sorted([(int(panels[sym]["ts"][br]), sym, int(br), lk) for sym, idxs in idxs_by_sym.items() for lk, br in enumerate(idxs)], key=lambda e: e[0])
    open_until: dict[str, int] = {}; r1_l, r2_l, yr_l, ts_l, sym_l, sess_l = [], [], [], [], [], []
    for ts_now, sym, bar_rel, lk in events:
        if ts_now < open_until.get(sym, -1): continue
        d = panels[sym]; sc = stream_scores[sym]
        if use_session_gate:
            if not _is_liquid_session(sym, ts_now): continue
            if float(d["spr2x_r"][bar_rel]) > max_2x_spr_r or float(d["spr_spike"][bar_rel]) > 2.25: continue
        if require_loop_agree and not bool(sc["agree"][lk]): continue
        qb = float(sc["q"][lk, 0]) - unc_pen * float(sc["std"][lk, 0]); qs = float(sc["q"][lk, 1]) - unc_pen * float(sc["std"][lk, 1])
        side = 1 if (qb >= edge_thr and qb > qs + 0.02) else (-1 if (qs >= edge_thr and qs > qb + 0.02) else 0)
        if side == 0: continue
        r1, r2, ex_ts = simulate_trade_dynamic(d, bar_rel, side, sc["probs_full"], exit_net, exit_cfg)
        open_until[sym] = ex_ts; r1_l.append(r1); r2_l.append(r2); yr_l.append(time.gmtime(ts_now).tm_year); ts_l.append(ts_now); sym_l.append(sym)
        hr = (ts_now // 3600) % 24; sess_l.append(3 if (hr >= 21 or hr < 1) else (0 if hr < 7 else (1 if hr < 13 else 2)))
    return score_trades(np.array(r1_l, dtype=np.float64), np.array(r2_l, dtype=np.float64), np.array(yr_l, dtype=np.int32), np.array(ts_l, dtype=np.int64), span_years=span_years, syms=sym_l, sessions=sess_l)


def calibrate_on_year(panels, cal_scores, cal_idxs, exit_net, target_min_t: int, target_max_t: int, is_student: bool = False):
    spr_grid = [0.14, 0.18, 0.24]; unc_grid = [0.0] if is_student else [0.0, 0.20]
    # All 4 exit presets ALWAYS keep active DoryExitCritic loser-cut & regime-flip protection ON!
    exit_presets = [
        ExitPolicyCfg(min_bars_before_exit=3, flip_prob=0.56, flip_gap=0.18, cut_val_thresh=-0.22, profit_val_thresh=-0.30, min_lock_r=1.35, be_trigger_r=1.15, partial_trigger_r=0.0, partial_close_frac=0.0, trail_start_r=1.65, trail_dist_r=0.75, runner_trigger_r=1.70, runner_prob=0.38, runner_tp_r=3.50),
        ExitPolicyCfg(min_bars_before_exit=3, flip_prob=0.58, flip_gap=0.20, cut_val_thresh=-0.24, profit_val_thresh=-0.32, min_lock_r=1.30, be_trigger_r=1.15, partial_trigger_r=1.65, partial_close_frac=0.30, trail_start_r=1.70, trail_dist_r=0.75, runner_trigger_r=1.75, runner_prob=0.38, runner_tp_r=3.50),
        ExitPolicyCfg(min_bars_before_exit=4, flip_prob=0.62, flip_gap=0.22, cut_val_thresh=-0.28, profit_val_thresh=-0.35, min_lock_r=1.45, be_trigger_r=1.25, partial_trigger_r=0.0, partial_close_frac=0.0, trail_start_r=1.80, trail_dist_r=0.80, runner_trigger_r=1.80, runner_prob=0.36, runner_tp_r=3.60),
        ExitPolicyCfg(min_bars_before_exit=4, flip_prob=0.60, flip_gap=0.22, cut_val_thresh=-0.26, profit_val_thresh=-0.38, min_lock_r=1.55, be_trigger_r=1.20, partial_trigger_r=0.0, partial_close_frac=0.0, trail_start_r=1.75, trail_dist_r=0.78, runner_trigger_r=1.75, runner_prob=0.36, runner_tp_r=3.60),
    ]
    def _cal_obj(m: dict[str, Any]) -> float:
        tr = m["trades"]; in_band = (target_min_t <= tr <= target_max_t)
        band_pen = 0.0 if in_band else -abs(tr - (target_min_t if tr < target_min_t else target_max_t)) * 0.12
        rr_mult = float(np.clip(0.88 + 0.20 * ((m["avg_rr_2x"] or 1.0) - 1.35), 0.78, 1.18))
        return m["net_r_2x"] + max(0.0, m["net_r_2x"]) * (rr_mult - 1.0) - 0.18 * m["max_dd_2x_r"] + band_pen

    max_s = max(spr_grid); q_vals_cal = []
    for sym, idxs in cal_idxs.items():
        d = panels[sym]; sc = cal_scores[sym]; ts_arr = d["ts"]; spr_arr = d["spr2x_r"]; spk_arr = d["spr_spike"]; q_arr = sc["q"]; ag_arr = sc["agree"]
        for lk, br in enumerate(idxs):
            bri = int(br)
            if not _is_liquid_session(sym, int(ts_arr[bri])): continue
            if float(spr_arr[bri]) > max_s or float(spk_arr[bri]) > 2.25: continue
            if (not is_student) and (not bool(ag_arr[lk])): continue
            qb0, qs0 = float(q_arr[lk, 0]), float(q_arr[lk, 1])
            if abs(qb0 - qs0) > 0.02: q_vals_cal.append(max(qb0, qs0))
    q_arr_all = np.array(q_vals_cal, dtype=np.float64) if q_vals_cal else np.array([0.0, 0.03, 0.06])
    edge_grid = sorted(set([round(float(v), 4) for v in np.quantile(q_arr_all, [0.45, 0.55, 0.65, 0.72, 0.78, 0.84, 0.89, 0.93, 0.96, 0.98])] + [0.00, 0.02, 0.04, 0.06, 0.09]))
    min_e = min(edge_grid); cand_events = []
    for sym, idxs in cal_idxs.items():
        d = panels[sym]; sc = cal_scores[sym]; ts_arr = d["ts"]; spr_arr = d["spr2x_r"]; spk_arr = d["spr_spike"]; q_arr = sc["q"]; ag_arr = sc["agree"]
        for lk, br in enumerate(idxs):
            bri = int(br); t_v = int(ts_arr[bri])
            if not _is_liquid_session(sym, t_v): continue
            if float(spr_arr[bri]) > max_s or float(spk_arr[bri]) > 2.25: continue
            if (not is_student) and (not bool(ag_arr[lk])): continue
            qb0, qs0 = float(q_arr[lk, 0]), float(q_arr[lk, 1])
            if abs(qb0 - qs0) <= 0.02 or max(qb0, qs0) < min_e: continue
            cand_events.append((t_v, sym, bri, lk))
    cand_events.sort(key=lambda e: e[0])

    top_entries, fallback_entries = [], []
    for edge_thr in edge_grid:
        for max_spr in spr_grid:
            for unc_p in unc_grid:
                m = _eval_stream_fast(panels, cal_scores, cal_idxs, edge_thr, max_spr, unc_p, not is_student, True, exit_net, exit_presets[0], 1.0, cand_events)
                item = (_cal_obj(m), edge_thr, max_spr, unc_p, not is_student)
                fallback_entries.append(item)
                if m["trades"] >= max(30, int(target_min_t * 0.45)): top_entries.append(item)
    ranked = top_entries if top_entries else fallback_entries; ranked.sort(key=lambda x: x[0], reverse=True)
    best_score = -1e18; best_cfg = (float(np.quantile(q_arr_all, 0.85)), 0.18, 0.0, not is_student, exit_presets[0])
    for _, edge_thr, max_spr, unc_p, req_ag in ranked[:3]:
        for ex_cfg in exit_presets:
            m = _eval_stream_fast(panels, cal_scores, cal_idxs, edge_thr, max_spr, unc_p, req_ag, True, exit_net, ex_cfg, 1.0, cand_events)
            obj = _cal_obj(m)
            if obj > best_score: best_score = obj; best_cfg = (edge_thr, max_spr, unc_p, req_ag, ex_cfg)
    return best_cfg


def run_wave13() -> None:
    t0 = time.time()
    sc_cfg = SCALE_CONFIGS.get(WAVE13_SCALE, SCALE_CONFIGS["kaggle"])
    probe = NexusV13OmniMTF380M(**sc_cfg)
    t_tot, t_act = probe.param_summary(); del probe
    print(f"=== Wave 13 Frontier [{WAVE13_SCALE}]: {t_tot/1e6:.1f}M-Total / {t_act/1e6:.1f}M-Active 6-TF (M5+M15+H1+H4+D1+W1) Raw-Tape Omni-MTF Foundation Trader on {DEVICE} (GPUs={N_GPUS}, BF16={USE_BF16_CUDA}, XLA={USE_XLA}, CPUs={os.cpu_count()}, LGB={HAS_LGB}) ===", flush=True)
    run_7stream_causality_and_symmetry_gates()
    panels = load_wave13_markets()
    if not panels: raise RuntimeError("No market panels loaded!")

    years_eval = [2021, 2022, 2023, 2024, 2025, 2026]
    tiers = {"hft_active": (600, 1800), "active_swing": (180, 440), "selective_alpha": (60, 160)}
    teacher_stream_by_yr, student_stream_by_yr = {}, {}
    final_prod_artifacts = None

    for test_yr in years_eval:
        ft0 = time.time()
        ts_cal_start = int(dt.datetime(test_yr - 1, 1, 1, tzinfo=dt.timezone.utc).timestamp())
        ts_test_start = int(dt.datetime(test_yr, 1, 1, tzinfo=dt.timezone.utc).timestamp())
        ts_test_end = int(dt.datetime(test_yr + 1, 1, 1, tzinfo=dt.timezone.utc).timestamp())

        teacher, gbdt_bundle, student, exit_net, probs_full_by_sym = fit_fold_models(panels, ts_cal_start, seed=131300 + test_yr)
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
            et, ms, up, ra, exc = t_cfgs[tname]
            mt = _eval_stream_fast(panels, test_t, test_idxs, et, ms, up, ra, True, exit_net, exc, 1.0)
            ets, mss, ups, ras, excs = s_cfgs[tname]
            ms_r = _eval_stream_fast(panels, test_s, test_idxs, ets, mss, ups, ras, True, exit_net, excs, 1.0)
            print(f"  [FOLD {test_yr} {tname:12s}] Omni380M: {mt['net_r_2x']:+7.2f}R (1x={mt['net_r_1x']:+7.2f}R, {mt['trades']:4d}t, AvgRR={mt['avg_rr_2x']}) | EdgeXL2.5M: {ms_r['net_r_2x']:+7.2f}R ({ms_r['trades']:4d}t, AvgRR={ms_r['avg_rr_2x']}) | {time.time()-ft0:.1f}s", flush=True)

        if test_yr == 2026: final_prod_artifacts = (teacher, student, exit_net, s_cfgs)
        else: del teacher, student
        del gbdt_bundle; gc.collect()
        if torch.cuda.is_available(): torch.cuda.empty_cache()

    def _run_6yr_continuous(stream_by_yr: dict, tier_name: str, mode: str) -> dict[str, Any]:
        use_gate = mode != "static_ungated"; use_exit = mode in ("dynamic_exit_v2", "wave13_full_dual_loop"); use_learner = mode == "wave13_full_dual_loop"
        graph = LearnerMemoryGraph(); pending: list[LearnerEpisode] = []; open_until: dict[str, int] = {}
        r1_l, r2_l, yr_l, ts_l, sym_l, sess_l = [], [], [], [], [], []; last_dream = 0
        for yr in years_eval:
            if yr not in stream_by_yr: continue
            sc_map, idxs_map, exit_net, cfgs = stream_by_yr[yr]
            edge_thr, max_spr, unc_p, req_ag, ex_cfg = cfgs[tier_name]
            events = sorted([(int(panels[sym]["ts"][br]), sym, int(br), lk) for sym, idxs in idxs_map.items() for lk, br in enumerate(idxs)], key=lambda e: e[0])
            for ts_now, sym, bar_rel, lk in events:
                if use_learner and pending:
                    keep = []
                    for ep in pending:
                        if ep.exit_ts <= ts_now: graph.ingest_settled_trade(ep, ts_now)
                        else: keep.append(ep)
                    pending = keep
                    if ts_now - last_dream >= 86_400 and graph.episodes: graph.dream(ts_now); last_dream = ts_now
                if ts_now < open_until.get(sym, -1): continue
                d = panels[sym]; sc = sc_map[sym]
                if use_gate:
                    if not _is_liquid_session(sym, ts_now): continue
                    if float(d["spr2x_r"][bar_rel]) > max_spr or float(d["spr_spike"][bar_rel]) > 2.25: continue
                if req_ag and not bool(sc["agree"][lk]): continue
                qb = float(sc["q"][lk, 0]) - unc_p * float(sc["std"][lk, 0]); qs = float(sc["q"][lk, 1]) - unc_p * float(sc["std"][lk, 1])
                x72 = d["X"][bar_rel]; hr = (ts_now // 3600) % 24
                sess = 3 if (hr >= 21 or hr < 1) else (0 if hr < 7 else (1 if hr < 13 else 2))
                vol_b = 0 if x72[13] < -0.25 else (1 if x72[13] < 0.15 else (2 if x72[13] < 0.45 else 3))
                fp8 = x72[[0, 2, 7, 8, 11, 13, 14, 16]].astype(np.float32)
                if use_learner: qb, qs = dory_learner_veto_adjust(qb, qs, graph.retrieve_context(sym, sess, vol_b, fp8, ts_now))
                side = 1 if (qb >= edge_thr and qb > qs + 0.02) else (-1 if (qs >= edge_thr and qs > qb + 0.02) else 0)
                if side == 0: continue
                r1, r2, ex_ts = simulate_trade_dynamic(d, bar_rel, side, sc["probs_full"], exit_net if use_exit else None, ex_cfg if use_exit else None)
                open_until[sym] = ex_ts; r1_l.append(r1); r2_l.append(r2); yr_l.append(time.gmtime(ts_now).tm_year); ts_l.append(ts_now); sym_l.append(sym); sess_l.append(sess)
                if use_learner: pending.append(LearnerEpisode(sym, sess, vol_b, side, r2, max(0.0, r1 - r2), ex_ts, fp8))
        span_yrs = max(1.0, (max(ts_l) - min(ts_l)) / (365.25 * 86400.0)) if len(ts_l) >= 2 else 6.0
        return score_trades(np.array(r1_l, dtype=np.float64), np.array(r2_l, dtype=np.float64), np.array(yr_l, dtype=np.int32), np.array(ts_l, dtype=np.int64), span_years=span_yrs, syms=sym_l, sessions=sess_l)

    teacher_res, student_res = {}, {}
    print("\n=== WAVE 13 FRONTIER OMNI-MTF 6-TIMEFRAME STRICT 6-YEAR UNSEEN WALK-FORWARD RESULTS (2021-2026) ===", flush=True)
    for tname in tiers:
        teacher_res[tname] = {}; student_res[tname] = {}
        for mode in ("static_ungated", "static_gated", "dynamic_exit_v2", "wave13_full_dual_loop"):
            rt = _run_6yr_continuous(teacher_stream_by_yr, tname, mode); rs = _run_6yr_continuous(student_stream_by_yr, tname, mode)
            teacher_res[tname][mode] = rt; student_res[tname][mode] = rs
            print(f"  [OMNI380M   {tname:15s} | {mode:21s}] 1x={rt['net_r_1x']:+8.2f}R | 2x={rt['net_r_2x']:+8.2f}R | {rt['trades']:5d}t ({rt['trades_per_year']:6.1f}/yr) | AvgRR={rt['avg_rr_2x']} | E[R]={rt['avg_r_per_trade_2x']:+.4f} | MaxDD={rt['max_dd_2x_r']:6.2f}R | Sh={rt['sharpe_daily_2x']:+.2f} | Yrs={rt['pos_years_2x']}/6", flush=True)
            if mode in ("dynamic_exit_v2", "wave13_full_dual_loop"):
                print(f"  [EDGEXL2.5M {tname:15s} | {mode:21s}] 1x={rs['net_r_1x']:+8.2f}R | 2x={rs['net_r_2x']:+8.2f}R | {rs['trades']:5d}t ({rs['trades_per_year']:6.1f}/yr) | AvgRR={rs['avg_rr_2x']} | E[R]={rs['avg_r_per_trade_2x']:+.4f} | MaxDD={rs['max_dd_2x_r']:6.2f}R | Sh={rs['sharpe_daily_2x']:+.2f} | Yrs={rs['pos_years_2x']}/6", flush=True)

    export_info = {}
    if final_prod_artifacts is not None:
        prod_teacher, prod_student, prod_exit_net, prod_cfgs = final_prod_artifacts
        op_json = {tn: {"edge_thr": round(float(prod_cfgs[tn][0]), 4), "rolling_rank_thr": 0.0, "max_2x_spr_r": round(float(prod_cfgs[tn][1]), 4), "cvar_pen": 0.0, "mfe_w": 0.0, "max_spread_spike": 2.25, "market_eb_hurdles": {}} for tn in prod_cfgs}
        export_info = export_wave13_artifacts(prod_teacher, prod_student, prod_exit_net, prod_cfgs["hft_active"][4], op_json, {
            "hft_active_edgexl_2x": student_res["hft_active"]["wave13_full_dual_loop"],
            "active_swing_edgexl_2x": student_res["active_swing"]["wave13_full_dual_loop"],
            "hft_active_omni380m_2x": teacher_res["hft_active"]["wave13_full_dual_loop"],
        })
        print(f"\nExported Wave 13 Frontier Omni-MTF + Model-Souped Pure-Rust EdgeXL (2.47M): {export_info}", flush=True)

    report = {
        "wave": f"Wave 13 Frontier — {t_tot/1e6:.1f}M-Total / {t_act/1e6:.1f}M-Active 6-TF (M5+M15+H1+H4+D1+W1) Raw-Tape Omni-MTF Foundation Trader + Rust-Exact ExitV2.2 + Learner-1 + 2.47M EdgeXL",
        "built_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "device": str(DEVICE), "elapsed_s": round(time.time() - t0, 1),
        "markets": sorted(panels.keys()), "teacher_total_params": t_tot, "teacher_active_params": t_act,
        "teacher_omni380m_ensemble": teacher_res, "rust_edge_xl_2m5": student_res, "exported_artifacts": export_info,
    }
    rep_path = OUT_DIR / "wave13_omni_mtf_380m_report.json"
    rep_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"Saved Wave 13 Frontier report -> {rep_path} (total elapsed={report['elapsed_s']}s)", flush=True)


if __name__ == "__main__":
    run_wave13()
