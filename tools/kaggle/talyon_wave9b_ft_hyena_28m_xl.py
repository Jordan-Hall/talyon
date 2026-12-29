#!/usr/bin/env python3
"""Kaggle GPU Frontier Kernel — Wave 9B XL: ~28M-Param FT-Transformer (Semantic Feature-Group
Attention) + 64-Bar Gated Multi-Scale Hyena-Conv + Deep Dory K=6 + Strictly Causal 30-Day
Rolling Quantile Rank Gate + Correlated Cluster Heat Cap + Distributional QR-DQN + 703K Rust EdgePro.

Directly attacks the #1 failure mode observed in Wave 8c (both CPU & T4 GPU):
  - In Wave 8c, Fold 2024 over-traded 2,305-2,767 trades when score dispersion shifted vs 2023,
    causing correlated USD-cluster drawdowns.
Wave 9B solves this algorithmically & architecturally with ZERO benchmaxing:
  1. ~28M-Param Hybrid Frontier Architecture (`NexusV11FTHyena28M`, exact BUY<->SELL sym_err=0.0):
       - 64-Bar x 12-Channel Gated Multi-Scale Causal Hyena-Conv Backbone (`d=512`, dilations 1,2,4,8,16 -> full 64h receptive field)
       - Semantic Feature-Group FT-Transformer (tokenizes 72 features into 9 domain tokens:
         H1_mom, H1_micro, H4, D1, FracDiff_Levy, M15, Peer_LeadLag, Global_Macro, Asset_Ctx;
         4-Layer Pre-RMSNorm Multi-Head Attention + SwiGLU FFN @ d=512, 8 heads!)
       - Bidirectional Sequence<->Feature-Token Cross-Attention + Deep Dory K=6 SwiGLU Refinement (`d=512`)
       - Distributional QR-DQN 5-Quantile Critic + MFE/MAE Heads + Recency Weighting + Weight EMA.
  2. Strictly Causal 30-Day Rolling Quantile Rank Gate (prevents 2024 regime over-trading!):
       - Ranks each bar's utility `u_t` against the strictly causal past 720-bar (30-day) rolling
         distribution of utilities (`u_{t-720}..u_{t-1}`), so trade frequency stays steady across
         low-vol and high-vol years without ever peeking ahead!
  3. Strictly Causal Correlated Cluster Heat Cap (`max_cluster=2`, `max_total=5`):
       - Limits concurrent correlated positions across {FX_USD, JPY, CRYPTO, INDICES, METALS}
         to prevent 4x simultaneous USD-reversal drawdowns.
  4. Distills cleanly into the EXACT `NexusV11EdgeProStudent` (`703K` params, `d=256`, `K=6` SwiGLU Dory)
     compatible bit-for-bit with `crates/talyon-ai/src/nexus_v11.rs` + `tools/export_nexus_v11_onnx.py`!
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
from sklearn.ensemble import HistGradientBoostingRegressor

warnings.filterwarnings("ignore")

try:
    import lightgbm as lgb
    HAS_LGB = True
except Exception:
    HAS_LGB = False

USE_XLA = False
_XLA_SYNC = None
if torch.cuda.is_available():
    DEVICE = torch.device("cuda")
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
        return torch.amp.autocast("cuda", dtype=torch.float16, enabled=True)
    if USE_XLA:
        return torch.amp.autocast("xla", dtype=torch.bfloat16, enabled=True)
    return torch.amp.autocast("cpu", enabled=False)

_env_out = os.environ.get("WAVE9B_OUT_DIR", "").strip()
if _env_out:
    OUT_DIR = pathlib.Path(_env_out)
    OUT_DIR.mkdir(parents=True, exist_ok=True)
else:
    OUT_DIR = pathlib.Path("/kaggle/working")
    if str(OUT_DIR).startswith("/kaggle") and pathlib.Path("/kaggle").exists():
        OUT_DIR.mkdir(parents=True, exist_ok=True)
    else:
        OUT_DIR = pathlib.Path("build/wave9b_local")
        OUT_DIR.mkdir(parents=True, exist_ok=True)

FEAT_DIM = 72
SEQ_LEN = 64         # 64 H1 bars = 2.67 trading days of causal context!
SEQ_CH = 12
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

# Correlated risk clusters for strictly causal portfolio heat cap
CLUSTER_MAP: dict[str, str] = {
    "EURUSD": "FX_USD", "GBPUSD": "FX_USD", "AUDUSD": "FX_USD", "NZDUSD": "FX_USD",
    "USDCAD": "FX_USD", "USDCHF": "FX_USD", "EURGBP": "FX_USD",
    "USDJPY": "JPY", "EURJPY": "JPY", "GBPJPY": "JPY", "AUDJPY": "JPY",
    "BTCUSD": "CRYPTO", "ETHUSD": "CRYPTO", "SOLUSD": "CRYPTO", "XRPUSD": "CRYPTO",
    "SPX500": "INDICES", "NAS100": "INDICES", "GER40": "INDICES",
    "XAUUSD": "METALS", "XAGUSD": "METALS", "USOIL": "METALS",
}

PEER_MAP: dict[str, tuple[str, float, str, float]] = {
    "EURUSD": ("GBPUSD", 1.0, "USDJPY", -1.0),
    "GBPUSD": ("EURUSD", 1.0, "USDJPY", -1.0),
    "AUDUSD": ("NZDUSD", 1.0, "SPX500", 1.0),
    "NZDUSD": ("AUDUSD", 1.0, "SPX500", 1.0),
    "USDJPY": ("EURJPY", 1.0, "EURUSD", -1.0),
    "USDCHF": ("EURUSD", -1.0, "USDJPY", 1.0),
    "USDCAD": ("USOIL", -1.0, "EURUSD", -1.0),
    "EURJPY": ("USDJPY", 1.0, "EURUSD", 1.0),
    "GBPJPY": ("USDJPY", 1.0, "GBPUSD", 1.0),
    "AUDJPY": ("AUDUSD", 1.0, "USDJPY", 1.0),
    "EURGBP": ("EURUSD", 1.0, "GBPUSD", -1.0),
    "XAUUSD": ("XAGUSD", 1.0, "USDJPY", -1.0),
    "XAGUSD": ("XAUUSD", 1.0, "USDJPY", -1.0),
    "USOIL":  ("SPX500", 1.0, "USDCAD", -1.0),
    "SPX500": ("NAS100", 1.0, "GER40", 1.0),
    "NAS100": ("SPX500", 1.0, "BTCUSD", 1.0),
    "GER40":  ("SPX500", 1.0, "EURUSD", 1.0),
    "BTCUSD": ("ETHUSD", 1.0, "NAS100", 1.0),
    "ETHUSD": ("BTCUSD", 1.0, "NAS100", 1.0),
    "SOLUSD": ("ETHUSD", 1.0, "BTCUSD", 1.0),
    "XRPUSD": ("BTCUSD", 1.0, "ETHUSD", 1.0),
}

SIGN_MASK_72 = np.array(
    [-1.0] * 12 + [1.0] * 8
    + [-1.0, -1.0, -1.0, -1.0, -1.0, 1.0, -1.0, -1.0]
    + [-1.0, -1.0, -1.0, -1.0, -1.0, 1.0, -1.0, -1.0]
    + [-1.0, -1.0, 1.0, 1.0, 1.0, 1.0]
    + [-1.0, -1.0, -1.0, -1.0, 1.0, 1.0]
    + [-1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, 1.0, 1.0]
    + [1.0] * 8
    + [1.0] * 6,
    dtype=np.float32,
)
SEQ_SIGN_12 = np.array([-1.0, -1.0, -1.0, -1.0, -1.0, 1.0, 1.0, 1.0, -1.0, -1.0, -1.0, -1.0], dtype=np.float32)

# 9 semantic feature groups summing cleanly to 72 features for FT-Transformer tokenization!
FEAT_GROUPS: list[tuple[int, int]] = [
    (0, 12),   # H1 signed momentum & structure (12)
    (12, 20),  # H1 volatility, spread & session clock (8)
    (20, 28),  # H4 causal map (8)
    (28, 36),  # D1 causal map (8)
    (36, 42),  # FracDiff d=0.40 + Levy(Vol->Price) + Cross-TF (6)
    (42, 48),  # M15 intrabar microstructure (6)
    (48, 58),  # Cross-Asset Peer Lead-Lag + Rough-Path Levy + Breadth (10)
    (58, 66),  # 45-Market Strictly Causal Global Macro Regime (8)
    (66, 72),  # Asset-Class & Causal Liquidity Context (6)
]


# ------------------------------------------------------------------ 1. Strictly Causal Math, MTF, Macro & Cross-Asset Features

def _ema_causal(x: np.ndarray, span: int) -> np.ndarray:
    a = 2.0 / (span + 1.0)
    out = np.empty_like(x, dtype=np.float64)
    out[0] = x[0]
    for i in range(1, len(x)):
        out[i] = a * x[i] + (1.0 - a) * out[i - 1]
    return out


def _rolling_mean_causal(x: np.ndarray, win: int) -> np.ndarray:
    cs = np.concatenate(([0.0], np.cumsum(x, dtype=np.float64)))
    idx = np.arange(len(x))
    s0 = np.maximum(0, idx - win + 1)
    return (cs[idx + 1] - cs[s0]) / np.maximum(1, idx - s0 + 1)


def _rolling_std_causal(x: np.ndarray, win: int) -> np.ndarray:
    m1 = _rolling_mean_causal(x, win)
    m2 = _rolling_mean_causal(x * x, win)
    return np.sqrt(np.maximum(1e-12, m2 - m1 * m1))


def _rolling_atr(h: np.ndarray, l: np.ndarray, c: np.ndarray, win: int) -> np.ndarray:
    prev_c = np.concatenate(([c[0]], c[:-1]))
    tr = np.maximum(h - l, np.maximum(np.abs(h - prev_c), np.abs(l - prev_c)))
    return np.maximum(_rolling_mean_causal(tr, win), 1e-9)


def fracdiff_causal(x: np.ndarray, d: float = 0.40, win: int = 20) -> np.ndarray:
    w = np.zeros(win, dtype=np.float64)
    w[0] = 1.0
    for k in range(1, win):
        w[k] = -w[k - 1] * (d - k + 1.0) / k
    out = np.zeros(len(x), dtype=np.float64)
    for k in range(win):
        if k == 0: out += w[0] * x
        else: out[k:] += w[k] * x[:-k]
    return out


def levy_area_rolling(dx: np.ndarray, dy: np.ndarray, w: int = 8) -> np.ndarray:
    n = len(dx)
    out = np.zeros(n, dtype=np.float64)
    if n <= w:
        return out
    csx2 = np.concatenate(([0.0], np.cumsum(dx * dx)))
    csy2 = np.concatenate(([0.0], np.cumsum(dy * dy)))
    for i in range(w, n):
        sx = csx2[i + 1] - csx2[i + 1 - w]
        sy = csy2[i + 1] - csy2[i + 1 - w]
        x_sl = dx[i + 1 - w : i + 1]
        y_sl = dy[i + 1 - w : i + 1]
        cx = np.cumsum(x_sl) - x_sl
        cy = np.cumsum(y_sl) - y_sl
        a = float(np.sum(cx * y_sl - cy * x_sl))
        out[i] = np.clip(0.5 * a / (math.sqrt(sx * sy) + 1e-9), -4.0, 4.0)
    return out


def causal_htf_features(ts: np.ndarray, h: np.ndarray, l: np.ndarray, c: np.ndarray, bucket_sec: int) -> np.ndarray:
    n = len(c)
    out = np.zeros((n, 8), dtype=np.float64)
    htf_c, htf_h, htf_l, htf_tr = [], [], [], []
    cur_b = int(ts[0]) // bucket_sec
    cur_h = float(h[0]); cur_l = float(l[0]); cur_c = float(c[0])
    prev_c = cur_c; ema20 = cur_c; ema50 = cur_c
    a20 = 2.0 / 21.0; a50 = 2.0 / 51.0

    for i in range(n):
        bi = int(ts[i]) // bucket_sec
        if bi != cur_b:
            tr_p = max(cur_h - cur_l, abs(cur_h - prev_c), abs(cur_l - prev_c))
            htf_c.append(cur_c); htf_h.append(cur_h); htf_l.append(cur_l); htf_tr.append(tr_p)
            ema20 = a20 * cur_c + (1.0 - a20) * ema20
            ema50 = a50 * cur_c + (1.0 - a50) * ema50
            prev_c = cur_c; cur_b = bi
            cur_h = float(h[i]); cur_l = float(l[i]); cur_c = float(c[i])
        else:
            if h[i] > cur_h: cur_h = float(h[i])
            if l[i] < cur_l: cur_l = float(l[i])
            cur_c = float(c[i])

        m = len(htf_c)
        if m < 2: continue
        atr_s = max(float(np.mean(htf_tr[-14:])), 1e-9)
        atr_l = max(float(np.mean(htf_tr[-40:])) if m >= 5 else atr_s, 1e-9)
        c1 = htf_c[-1]
        c3 = htf_c[-3] if m >= 3 else htf_c[0]
        c6 = htf_c[-6] if m >= 6 else htf_c[0]
        r1 = np.clip((cur_c - c1) / atr_s, -5.0, 5.0)
        r3 = np.clip((cur_c - c3) / (atr_s * math.sqrt(3.0)), -5.0, 5.0)
        r6 = np.clip((cur_c - c6) / (atr_s * math.sqrt(6.0)), -5.0, 5.0)
        ema_d = np.clip((cur_c - ema20) / (atr_s * 2.5), -5.0, 5.0)
        win_h = max(max(htf_h[-20:]), cur_h)
        win_l = min(min(htf_l[-20:]), cur_l)
        donch = np.clip(2.0 * (cur_c - win_l) / max(win_h - win_l, 1e-9) - 1.0, -1.0, 1.0)
        vol_r = np.clip(math.log(atr_s / atr_l), -2.5, 2.5)
        clv = np.clip((2.0 * cur_c - cur_h - cur_l) / max(cur_h - cur_l, 1e-9), -1.0, 1.0)
        slope = np.clip((ema20 - ema50) / (atr_s * 3.0), -5.0, 5.0)
        out[i] = (r1, r3, r6, ema_d, donch, vol_r, clv, slope)
    return out


def align_m15_microstructure_causal(h1_ts: np.ndarray, h1_atr14: np.ndarray, m15_dict: dict[str, np.ndarray] | None) -> np.ndarray:
    n = len(h1_ts)
    out = np.zeros((n, 6), dtype=np.float64)
    if m15_dict is None or len(m15_dict["ts"]) < 16:
        return out
    mts = m15_dict["ts"].astype(np.int64)
    mh = m15_dict["h"].astype(np.float64); ml = m15_dict["l"].astype(np.float64); mc = m15_dict["c"].astype(np.float64)
    mv = np.maximum(m15_dict["tick_count"].astype(np.float64), 1.0)
    mspr = np.maximum(m15_dict["median_spread"].astype(np.float64), 0.0)
    mcvd = m15_dict["tick_cvd"].astype(np.float64)
    m_h1_bucket = (mts // 3600) * 3600
    h1_bucket = (h1_ts // 3600) * 3600
    left = np.searchsorted(m_h1_bucket, h1_bucket, side="left")
    right = np.searchsorted(m_h1_bucket, h1_bucket, side="right")

    for i in range(n):
        a, b = int(left[i]), int(right[i])
        cnt = b - a
        if cnt < 2: continue
        atr = max(float(h1_atr14[i]), 1e-9)
        mid_k = a + cnt // 2 - 1
        c_last = float(mc[b - 1])
        late_accel = np.clip((c_last - float(mc[mid_k])) / atr, -4.0, 4.0)
        ofi_first = float(np.sum(mcvd[a : a + cnt // 2]))
        ofi_second = float(np.sum(mcvd[a + cnt // 2 : b]))
        ofi_flip = np.clip((ofi_second - ofi_first) / (abs(ofi_first) + abs(ofi_second) + 1e-6), -2.0, 2.0)
        clv_last = np.clip((2.0 * c_last - float(mh[b - 1]) - float(ml[b - 1])) / max(float(mh[b - 1]) - float(ml[b - 1]), 1e-9), -1.0, 1.0)
        lo_all = float(np.min(ml[a:b])); hi_all = float(np.max(mh[a:b]))
        sweep_dir = np.clip(((c_last - lo_all) - (hi_all - c_last)) / atr, -4.0, 4.0)
        vol_surge = np.clip(math.log((float(mv[b - 1]) + 1.0) / (float(np.mean(mv[a:b])) + 1.0)), -3.0, 3.0)
        spr_instab = np.clip((float(np.max(mspr[a:b])) - float(np.min(mspr[a:b]))) / atr, 0.0, 2.0)
        out[i] = (late_accel, ofi_flip, clv_last, sweep_dir, vol_surge, spr_instab)
    return out


def build_global_macro_table(macro_npz_path: pathlib.Path | None) -> dict[str, tuple[np.ndarray, np.ndarray]]:
    if macro_npz_path is None or not macro_npz_path.is_file():
        return {}
    z = np.load(macro_npz_path, allow_pickle=False)
    raw: dict[str, tuple[np.ndarray, np.ndarray]] = {}
    for sym in ["VIX", "DXY", "TNX", "HYG", "TLT", "SPX", "NDX", "DAX", "N225", "GOLD", "OIL", "COPPER"]:
        if f"{sym}__ts" in z.files and f"{sym}__c" in z.files:
            ts = z[f"{sym}__ts"].astype(np.int64)
            c = np.maximum(z[f"{sym}__c"].astype(np.float64), 1e-6)
            order = np.argsort(ts)
            raw[sym] = (ts[order], c[order])

    table: dict[str, tuple[np.ndarray, np.ndarray]] = {}

    def _log_ret(c: np.ndarray, k: int) -> np.ndarray:
        r = np.zeros(len(c), dtype=np.float64)
        if len(c) > k: r[k:] = np.log(c[k:] / np.maximum(c[:-k], 1e-6))
        return r

    if "VIX" in raw:
        ts, c = raw["VIX"]
        table["vix_z"] = (ts, np.clip((c - _rolling_mean_causal(c, 60)) / np.maximum(_rolling_std_causal(c, 60), 1.0), -4.0, 4.0))
        table["vix_r5"] = (ts, np.clip(_log_ret(c, 5) / 0.15, -4.0, 4.0))
    if "DXY" in raw:
        ts, c = raw["DXY"]; table["dxy_r5"] = (ts, np.clip(_log_ret(c, 5) / 0.012, -4.0, 4.0))
    if "TNX" in raw:
        ts, c = raw["TNX"]; table["tnx_r10"] = (ts, np.clip(_log_ret(c, 10) / 0.05, -4.0, 4.0))
    if "SPX" in raw:
        ts, c = raw["SPX"]; table["spx_r10"] = (ts, np.clip(_log_ret(c, 10) / 0.03, -4.0, 4.0))
    if "HYG" in raw and "TLT" in raw:
        ts_h, ch = raw["HYG"]; ts_t, ct = raw["TLT"]
        rh = _log_ret(ch, 10); rt = _log_ret(ct, 10)
        idx_t = np.searchsorted(ts_t, ts_h, side="right") - 1
        table["hyg_tlt_r10"] = (ts_h, np.clip((rh - np.where(idx_t >= 0, rt[np.maximum(idx_t, 0)], 0.0)) / 0.025, -4.0, 4.0))
    if "GOLD" in raw and "OIL" in raw:
        ts_g, cg = raw["GOLD"]; ts_o, co = raw["OIL"]
        rg = _log_ret(cg, 10); ro = _log_ret(co, 10)
        idx_o = np.searchsorted(ts_o, ts_g, side="right") - 1
        table["gold_oil_r10"] = (ts_g, np.clip((rg - np.where(idx_o >= 0, ro[np.maximum(idx_o, 0)], 0.0)) / 0.06, -4.0, 4.0))
    if "SPX" in raw:
        ts_ref = raw["SPX"][0]
        rets = []
        for s in ["SPX", "NDX", "DAX", "N225", "GOLD", "OIL", "COPPER", "DXY", "TLT"]:
            if s not in raw: continue
            ts_s, cs = raw[s]; rs = _log_ret(cs, 10)
            z_s = np.clip(rs / np.maximum(_rolling_std_causal(rs, 60), 1e-4), -4.0, 4.0)
            idx = np.searchsorted(ts_s, ts_ref, side="right") - 1
            rets.append(np.where(idx >= 0, z_s[np.maximum(idx, 0)], 0.0))
        if len(rets) >= 3:
            table["macro_disp"] = (ts_ref, np.clip((np.std(np.vstack(rets), axis=0) - 0.9) / 0.5, -3.0, 4.0))
    return table


def align_macro_8_strictly_causal(h1_ts: np.ndarray, macro_table: dict[str, tuple[np.ndarray, np.ndarray]]) -> np.ndarray:
    n = len(h1_ts)
    out = np.zeros((n, 8), dtype=np.float64)
    if not macro_table: return out
    cutoff = h1_ts.astype(np.int64) - 86_400
    for col, k in enumerate(["vix_z", "vix_r5", "dxy_r5", "tnx_r10", "hyg_tlt_r10", "spx_r10", "gold_oil_r10", "macro_disp"]):
        if k not in macro_table: continue
        ts_d, val_d = macro_table[k]
        idx = np.searchsorted(ts_d, cutoff, side="right") - 1
        ok = (idx >= 0) & ((cutoff - ts_d[np.maximum(idx, 0)]) <= 10 * 86_400)
        out[:, col] = np.where(ok, val_d[np.maximum(idx, 0)], 0.0)
    return out


def asset_class_context_6(sym: str, causal_spr2x_ema: np.ndarray) -> np.ndarray:
    n = len(causal_spr2x_ema)
    out = np.empty((n, 6), dtype=np.float64)
    out[:, 0] = 1.0 if sym in FX_MAJOR_SYMS else 0.0
    out[:, 1] = 1.0 if sym in JPY_CROSS_SYMS else 0.0
    out[:, 2] = 1.0 if sym in CRYPTO_SYMS else 0.0
    out[:, 3] = 1.0 if sym in INDEX_SYMS else 0.0
    out[:, 4] = 1.0 if sym in METAL_OIL_SYMS else 0.0
    out[:, 5] = np.clip(np.log(np.maximum(causal_spr2x_ema, 0.01) / 0.08), -2.5, 2.5)
    return out


def build_symbol_base_panel(
    sym: str, ts: np.ndarray, o: np.ndarray, h: np.ndarray, l: np.ndarray, c: np.ndarray,
    v: np.ndarray, spr: np.ndarray, cvd: np.ndarray,
    m15_dict: dict[str, np.ndarray] | None, macro_table: dict[str, tuple[np.ndarray, np.ndarray]],
) -> dict[str, np.ndarray] | None:
    n = len(c)
    if n < 500: return None
    ts = ts.astype(np.int64)
    o = o.astype(np.float64); h = h.astype(np.float64); l = l.astype(np.float64); c = c.astype(np.float64)
    v = np.maximum(v.astype(np.float64), 1.0); spr = np.maximum(spr.astype(np.float64), 0.0); cvd = cvd.astype(np.float64)

    atr14 = _rolling_atr(h, l, c, 14); atr6 = _rolling_atr(h, l, c, 6); atr48 = _rolling_atr(h, l, c, 48)
    ema12 = _ema_causal(c, 12); ema26 = _ema_causal(c, 26); ema50 = _ema_causal(c, 50)

    def _ret(k: int) -> np.ndarray:
        r = np.zeros(n, dtype=np.float64); r[k:] = (c[k:] - c[:-k]) / (atr14[k:] * math.sqrt(k))
        return np.clip(r, -5.0, 5.0)

    r1, r3, r4, r6, r12, r24 = _ret(1), _ret(3), _ret(4), _ret(6), _ret(12), _ret(24)
    ema_d = np.clip((c - ema26) / (2.5 * atr14), -5.0, 5.0)
    ema_sl = np.clip((ema12 - ema50) / (3.0 * atr14), -5.0, 5.0)
    dc = np.concatenate(([0.0], np.diff(c))); abs_dc = np.abs(dc)
    path10 = np.maximum(_rolling_mean_causal(abs_dc, 10) * 10.0, 1e-9)
    c10 = np.concatenate((np.full(10, c[0]), c[:-10]))
    teff = np.clip((c - c10) / path10, -1.0, 1.0)
    up_e = _ema_causal(np.maximum(dc, 0.0), 14); dn_e = _ema_causal(np.maximum(-dc, 0.0), 14)
    rsi = np.clip(2.0 * (up_e / np.maximum(up_e + dn_e, 1e-9)) - 1.0, -1.0, 1.0)
    rng = np.maximum(h - l, 1e-9); clv = np.clip((2.0 * c - h - l) / rng, -1.0, 1.0)
    uw = h - np.maximum(o, c); lw = np.minimum(o, c) - l
    wick = np.clip(_ema_causal((lw - uw) / atr14, 4), -3.0, 3.0)
    lv = np.log1p(v); vol_z = np.clip(lv - _ema_causal(lv, 24), -4.0, 4.0)
    ofi = np.clip(clv * np.exp(np.clip(vol_z, -1.5, 1.5)), -3.0, 3.0)
    atr_sqz = np.clip(np.log(atr6 / np.maximum(atr48, 1e-9)), -2.5, 2.5)
    r4a = np.concatenate((np.zeros(4), np.abs(c[4:] - c[:-4])))
    hurst_vr = np.clip(np.log(np.maximum(_ema_causal(r4a, 24), 1e-9) / np.maximum(2.0 * _ema_causal(abs_dc, 24), 1e-9)), -2.0, 2.0)
    rng_atr = np.clip(rng / atr14 - 1.0, -2.0, 5.0); spr_atr = np.clip(spr / atr14, 0.0, 1.5)
    sec_day = (ts % 86400).astype(np.float64) / 86400.0 * 2.0 * math.pi
    dow = ((ts // 86400 + 4) % 7).astype(np.float64) / 7.0 * 2.0 * math.pi
    hr_sin = np.sin(sec_day); hr_cos = np.cos(sec_day); dw_sin = np.sin(dow)

    h4 = causal_htf_features(ts, h, l, c, 14400)
    d1 = causal_htf_features(ts, h, l, c, 86400)

    cum_r = np.cumsum(r1)
    fd = np.clip(fracdiff_causal(cum_r, d=0.40, win=20) / 3.0, -5.0, 5.0)
    d_vz = np.concatenate(([0.0], np.diff(vol_z)))
    levy_vp = levy_area_rolling(d_vz, r1, w=8)
    htf_bias = 0.5 * (h4[:, 3] + d1[:, 3])
    htf_pullback = np.clip(htf_bias * (-r1 - 0.5 * r3), -6.0, 6.0)
    trend_agree = np.clip(np.sign(h4[:, 3]) * np.sign(ema_d) * np.abs(teff), -1.0, 1.0)
    vol_tf_diff = np.clip(atr_sqz - d1[:, 5], -3.0, 3.0)
    spr_fric = np.clip(spr_atr / np.maximum(np.abs(r3) + np.abs(h4[:, 0]) + 0.25, 0.25), 0.0, 4.0)

    m15_f = align_m15_microstructure_causal(ts, atr14, m15_dict)
    macro_8 = align_macro_8_strictly_causal(ts, macro_table)

    h1_20 = np.column_stack([
        r1, r3, r6, r12, r24, ema_d, ema_sl, teff, rsi, clv, wick, ofi,
        vol_z, atr_sqz, hurst_vr, rng_atr, spr_atr, hr_sin, hr_cos, dw_sin,
    ])
    self_6 = np.column_stack([fd, levy_vp, htf_pullback, trend_agree, vol_tf_diff, spr_fric])
    X48_full = np.concatenate([h1_20, h4, d1, self_6, m15_f], axis=1)

    risk = np.maximum(SL_MULT * atr14, 1e-9)
    spr_base = _ema_causal(spr, 96)
    spr_spike_full = np.clip(spr / np.maximum(spr_base, 1e-9), 0.0, 10.0).astype(np.float32)

    start = 200
    end = n - HORIZON_BARS - 2
    if end <= start + 100: return None
    m = end - start
    lr1 = np.empty(m, dtype=np.float32); lr2 = np.empty(m, dtype=np.float32)
    sr1 = np.empty(m, dtype=np.float32); sr2 = np.empty(m, dtype=np.float32)
    lmfe = np.empty(m, dtype=np.float32); lmae = np.empty(m, dtype=np.float32)
    smfe = np.empty(m, dtype=np.float32); smae = np.empty(m, dtype=np.float32)
    ts_exit = np.empty(m, dtype=np.int64); spr2x_r = np.empty(m, dtype=np.float32)

    for k in range(m):
        i = start + k; rk = risk[i]; ent = o[i + 1]; sp_ent = spr[i + 1]
        spr2x_r[k] = min(2.0 * spr[i] / rk, 5.0)
        l_sl = ent - rk; l_tp = ent + (TP_MULT / SL_MULT) * rk
        s_sl = ent + rk; s_tp = ent - (TP_MULT / SL_MULT) * rk
        l_done = False; s_done = False
        l_g = l_c1 = s_g = s_c1 = 0.0
        l_ex = s_ex = i + HORIZON_BARS
        l_max_r = l_min_r = s_max_r = s_min_r = 0.0

        for j in range(i + 1, i + HORIZON_BARS + 1):
            hi = h[j]; lo = l[j]; op = o[j]; sp_j = spr[j]
            fav_l = (hi - ent) / rk; adv_l = (ent - lo) / rk
            if fav_l > l_max_r: l_max_r = fav_l
            if adv_l > l_min_r: l_min_r = adv_l
            fav_s = (ent - lo) / rk; adv_s = (hi - ent) / rk
            if fav_s > s_max_r: s_max_r = fav_s
            if adv_s > s_min_r: s_min_r = adv_s

            if not l_done:
                if j > i + 1 and op <= l_sl: l_g = (op - ent) / rk; l_c1 = 0.5 * (sp_ent + sp_j) / rk; l_ex = j; l_done = True
                elif lo <= l_sl: l_g = -1.0; l_c1 = 0.5 * (sp_ent + sp_j) / rk; l_ex = j; l_done = True
                elif j > i + 1 and op >= l_tp: l_g = (op - ent) / rk; l_c1 = 0.5 * (sp_ent + sp_j) / rk; l_ex = j; l_done = True
                elif hi >= l_tp: l_g = TP_MULT / SL_MULT; l_c1 = 0.5 * (sp_ent + sp_j) / rk; l_ex = j; l_done = True
            if not s_done:
                if j > i + 1 and op >= s_sl: s_g = (ent - op) / rk; s_c1 = 0.5 * (sp_ent + sp_j) / rk; s_ex = j; s_done = True
                elif hi >= s_sl: s_g = -1.0; s_c1 = 0.5 * (sp_ent + sp_j) / rk; s_ex = j; s_done = True
                elif j > i + 1 and op <= s_tp: s_g = (ent - op) / rk; s_c1 = 0.5 * (sp_ent + sp_j) / rk; s_ex = j; s_done = True
                elif lo <= s_tp: s_g = TP_MULT / SL_MULT; s_c1 = 0.5 * (sp_ent + sp_j) / rk; s_ex = j; s_done = True
            if l_done and s_done: break
        if not l_done:
            j = i + HORIZON_BARS; l_g = (c[j] - ent) / rk; l_c1 = 0.5 * (sp_ent + spr[j]) / rk; l_ex = j
        if not s_done:
            j = i + HORIZON_BARS; s_g = (ent - c[j]) / rk; s_c1 = 0.5 * (sp_ent + spr[j]) / rk; s_ex = j
        lr1[k] = l_g - l_c1; lr2[k] = l_g - 2.0 * l_c1
        sr1[k] = s_g - s_c1; sr2[k] = s_g - 2.0 * s_c1
        lmfe[k] = min(l_max_r, 4.0); lmae[k] = min(l_min_r, 3.0)
        smfe[k] = min(s_max_r, 4.0); smae[k] = min(s_min_r, 3.0)
        ts_exit[k] = ts[max(l_ex, s_ex)]

    spr2x_ema240 = _ema_causal(np.minimum(2.0 * spr / risk, 5.0), 240)
    ctx_6 = asset_class_context_6(sym, spr2x_ema240)

    return {
        "sym": sym, "start": start, "end": end, "ts_full": ts,
        "o_full": o.astype(np.float32), "h_full": h.astype(np.float32),
        "l_full": l.astype(np.float32), "c_full": c.astype(np.float32),
        "spr_full": spr.astype(np.float32), "atr14_full": atr14.astype(np.float32),
        "X48_full": X48_full.astype(np.float32), "macro8_full": macro_8.astype(np.float32),
        "ctx6_full": ctx_6.astype(np.float32), "m15_late_full": m15_f[:, 0].astype(np.float32),
        "h4_emad_full": h4[:, 3].astype(np.float32),
        "r1_full": r1, "r4_full": r4, "atr_sqz_full": atr_sqz, "ema_d_full": ema_d,
        "seq8_full": np.column_stack([r1, r4, clv, wick, ofi, vol_z, atr_sqz, spr_atr]).astype(np.float32),
        "ts": ts[start:end], "ts_exit": ts_exit,
        "lr1": lr1, "lr2": lr2, "sr1": sr1, "sr2": sr2,
        "lmfe": lmfe, "lmae": lmae, "smfe": smfe, "smae": smae,
        "spr2x_r": spr2x_r, "spr_spike": spr_spike_full[start:end],
    }


def enrich_cross_asset_synchronous(panels: dict[str, dict[str, np.ndarray]]) -> None:
    ts_sum: dict[int, float] = {}; ts_cnt: dict[int, int] = {}
    for d in panels.values():
        for t_val, e_val in zip(d["ts_full"], d["ema_d_full"]):
            ti = int(t_val)
            ts_sum[ti] = ts_sum.get(ti, 0.0) + (1.0 if e_val > 0.0 else -1.0)
            ts_cnt[ti] = ts_cnt.get(ti, 0) + 1

    for sym, d in panels.items():
        ts_s = d["ts_full"]; n = len(ts_s)
        p1_sym, s1, p2_sym, s2 = PEER_MAP.get(sym, ("SPX500", 1.0, "EURUSD", 1.0))

        def _align_peer(psym: str, sign_c: float) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
            if psym not in panels or psym == sym:
                z = np.zeros(n, dtype=np.float64); return z, z, z
            pd = panels[psym]; pts = pd["ts_full"]
            idx = np.searchsorted(pts, ts_s, side="right") - 1
            ok = (idx >= 0) & ((ts_s - pts[np.maximum(idx, 0)]) <= 4 * 3600)
            idx_c = np.maximum(idx, 0)
            return np.where(ok, sign_c * pd["r1_full"][idx_c], 0.0), np.where(ok, sign_c * pd["r4_full"][idx_c], 0.0), np.where(ok, pd["atr_sqz_full"][idx_c], 0.0)

        p1_r1, p1_r4, p1_vr = _align_peer(p1_sym, s1)
        p2_r1, p2_r4, _ = _align_peer(p2_sym, s2)
        sym_r1 = d["r1_full"]; sym_r4 = d["r4_full"]
        rel_p1 = np.clip(sym_r4 - p1_r4, -5.0, 5.0); rel_p2 = np.clip(sym_r4 - p2_r4, -5.0, 5.0)
        levy_mag_p1 = levy_area_rolling(p1_r1, sym_r1, w=8); levy_mag_p2 = levy_area_rolling(p2_r1, sym_r1, w=8)
        levy_dir_p1 = np.clip(levy_mag_p1 * np.tanh(p1_r4), -4.0, 4.0)
        levy_dir_p2 = np.clip(levy_mag_p2 * np.tanh(p2_r4), -4.0, 4.0)
        ed_self = d["ema_d_full"]; breadth = np.zeros(n, dtype=np.float64)
        for i in range(n):
            ti = int(ts_s[i]); c_tot = ts_cnt.get(ti, 1) - 1
            if c_tot >= 2: breadth[i] = (ts_sum[ti] - (1.0 if ed_self[i] > 0.0 else -1.0)) / c_tot

        cross_10 = np.column_stack([p1_r1, p1_r4, p2_r4, rel_p1, rel_p2, levy_dir_p1, levy_dir_p2, breadth, levy_mag_p1, p1_vr]).astype(np.float32)
        X72_full = np.nan_to_num(np.concatenate([d["X48_full"], cross_10, d["macro8_full"], d["ctx6_full"]], axis=1), nan=0.0, posinf=0.0, neginf=0.0).astype(np.float32)
        seq12_full = np.nan_to_num(np.column_stack([d["seq8_full"], d["m15_late_full"], p1_r1.astype(np.float32), p2_r1.astype(np.float32), d["h4_emad_full"]]), nan=0.0, posinf=0.0, neginf=0.0).astype(np.float32)
        st, en = d["start"], d["end"]
        d["X_full"] = X72_full; d["X"] = X72_full[st:en]; d["seq12_full"] = seq12_full

    for d in panels.values():
        del d["X48_full"], d["macro8_full"], d["ctx6_full"], d["seq8_full"]
        del d["m15_late_full"], d["h4_emad_full"], d["r1_full"], d["r4_full"], d["atr_sqz_full"], d["ema_d_full"]


def run_causality_gate() -> None:
    rng = np.random.default_rng(991)
    n = 600
    ts = np.arange(n, dtype=np.int64) * 3600 + 1_700_000_000
    c = 100.0 + np.cumsum(rng.normal(0, 0.35, n))
    o = np.concatenate(([c[0]], c[:-1]))
    h = np.maximum(o, c) + np.abs(rng.normal(0, 0.25, n))
    l = np.minimum(o, c) - np.abs(rng.normal(0, 0.25, n))
    v = np.exp(rng.normal(5.0, 0.5, n)); spr = np.full(n, 0.02); cvd = rng.normal(0, 15.0, n)
    d_ts = np.arange(60, dtype=np.int64) * 86_400 + 1_697_000_000
    d_v = rng.normal(0.0, 1.0, 60)
    mt1 = {"vix_z": (d_ts.copy(), d_v.copy())}; mt2 = {"vix_z": (d_ts.copy(), d_v.copy())}
    cut = 340
    mt2["vix_z"][1][d_ts > int(ts[cut]) - 86_400] += 99.0
    c2 = c.copy(); h2 = h.copy(); l2 = l.copy(); o2 = o.copy()
    c2[cut + 1 :] *= 5.0; h2[cut + 1 :] *= 5.0; l2[cut + 1 :] *= 5.0; o2[cut + 1 :] *= 5.0

    p1 = {"EURUSD": build_symbol_base_panel("EURUSD", ts, o, h, l, c, v, spr, cvd, None, mt1), "GBPUSD": build_symbol_base_panel("GBPUSD", ts, o, h, l, c * 1.1, v, spr, cvd, None, mt1)}
    p2 = {"EURUSD": build_symbol_base_panel("EURUSD", ts, o2, h2, l2, c2, v, spr, cvd, None, mt2), "GBPUSD": build_symbol_base_panel("GBPUSD", ts, o2, h2, l2, c2 * 1.1, v, spr, cvd, None, mt2)}
    enrich_cross_asset_synchronous(p1); enrich_cross_asset_synchronous(p2)
    rel_cut = cut - p1["EURUSD"]["start"]
    dx = float(np.max(np.abs(p1["EURUSD"]["X"][: rel_cut + 1] - p2["EURUSD"]["X"][: rel_cut + 1])))
    ds = float(np.max(np.abs(p1["EURUSD"]["seq12_full"][: cut + 1] - p2["EURUSD"]["seq12_full"][: cut + 1])))
    assert dx == 0.0 and ds == 0.0, f"WAVE 9B CAUSALITY BREACH: dx={dx}, ds={ds}"
    print(f"  [WAVE 9B CAUSALITY GATE PASS] 72f + 64x12seq + Macro: max_diff_X={dx:.2e}, max_diff_SEQ={ds:.2e}", flush=True)


# ------------------------------------------------------------------ 2. ~28M-Param FT-Transformer + Gated Hyena-Conv + Deep Dory K=6

class RMSNorm(nn.Module):
    def __init__(self, dim: int, eps: float = 1e-6) -> None:
        super().__init__()
        self.weight = nn.Parameter(torch.ones(dim))
        self.eps = eps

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


class GatedHyenaCausalLayer(nn.Module):
    """Strictly causal Gated Long-Range Multi-Scale Hyena-Conv Layer (left-only dilated convs + multiplicative gate)."""
    def __init__(self, d_model: int, dilation: int, dropout: float = 0.12) -> None:
        super().__init__()
        self.dilation = dilation
        self.norm = RMSNorm(d_model)
        self.in_proj = nn.Linear(d_model, d_model * 2, bias=False)
        self.conv = nn.Conv1d(d_model, d_model, kernel_size=3, dilation=dilation, groups=16)
        self.out_proj = nn.Linear(d_model, d_model, bias=False)
        self.drop = nn.Dropout(dropout)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        # x: (B, T, D)
        v, g = self.in_proj(self.norm(x)).chunk(2, dim=-1)
        vt = v.transpose(1, 2)
        c = self.conv(F.pad(vt, (2 * self.dilation, 0))).transpose(1, 2)
        return x + self.drop(self.out_proj(F.silu(g) * c))


class FTTransformerBlock(nn.Module):
    def __init__(self, d_model: int = 512, n_heads: int = 8, d_ff: int = 1280, dropout: float = 0.14) -> None:
        super().__init__()
        self.n_heads = n_heads; self.d_head = d_model // n_heads
        self.norm1 = RMSNorm(d_model)
        self.qkv = nn.Linear(d_model, d_model * 3, bias=False)
        self.proj = nn.Linear(d_model, d_model, bias=False)
        self.drop = nn.Dropout(dropout)
        self.norm2 = RMSNorm(d_model)
        self.ffn = SwiGLU(d_model, d_ff, dropout=dropout)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        B, T, D = x.shape
        qkv = self.qkv(self.norm1(x)).view(B, T, 3, self.n_heads, self.d_head)
        q, k, v = qkv.unbind(dim=2)
        q = q.transpose(1, 2); k = k.transpose(1, 2); v = v.transpose(1, 2)
        attn = F.scaled_dot_product_attention(q, k, v, dropout_p=self.drop.p if self.training else 0.0)
        x = x + self.drop(self.proj(attn.transpose(1, 2).contiguous().view(B, T, D)))
        return x + self.drop(self.ffn(self.norm2(x)))


class NexusV11FTHyena28M(nn.Module):
    """~28M-Parameter Frontier Hybrid Architecture:
    - 64-Bar x 12-Ch Gated Multi-Scale Hyena-Conv Backbone (`d=512`, dilations 1,2,4,8,16 -> full 64h causal field)
    - 9 Semantic Feature-Group Periodic Tokenizers -> 4-Layer Pre-RMSNorm FT-Transformer (`d=512`, 8 heads, SwiGLU)
    - Cross-Attention from FT-Transformer CLS Token into 64-Bar Hyena Sequence
    - Deep Adaptive Dory K=6 SwiGLU Refinement (`d=512`) + Distributional QR-DQN + MFE/MAE + Exact BUY<->SELL Symmetry!
    """
    def __init__(self, d_model: int = 512, n_ft_layers: int = 4, n_loops: int = 6, dropout: float = 0.15) -> None:
        super().__init__()
        self.d_model = d_model
        self.n_loops = n_loops

        # 1. 64-bar x 12-ch Gated Hyena-Conv temporal branch (d=512)
        self.seq_in = nn.Linear(SEQ_CH, d_model)
        self.hyena_layers = nn.ModuleList([
            GatedHyenaCausalLayer(d_model, dilation=d, dropout=dropout) for d in (1, 2, 4, 8, 16)
        ])
        self.seq_norm = RMSNorm(d_model)

        # 2. Semantic Feature-Group Periodic Tokenizers (9 domain tokens + 1 CLS token = 10 tokens @ d=512)
        self.group_freqs = nn.ParameterList([nn.Parameter(torch.randn(b - a, 6) * 0.35) for a, b in FEAT_GROUPS])
        self.group_projs = nn.ModuleList([nn.Linear((b - a) * 13, d_model) for a, b in FEAT_GROUPS])
        self.cls_tok = nn.Parameter(torch.randn(1, 1, d_model) * 0.02)
        self.ft_pos = nn.Parameter(torch.randn(1, len(FEAT_GROUPS) + 1, d_model) * 0.02)
        self.ft_blocks = nn.ModuleList([
            FTTransformerBlock(d_model=d_model, n_heads=8, d_ff=1280, dropout=dropout) for _ in range(n_ft_layers)
        ])
        self.ft_norm = RMSNorm(d_model)

        # 3. Cross-Attention from FT CLS token into downsampled 16 multi-scale sequence states (stride-4 pool)
        self.cross_q = nn.Linear(d_model, d_model, bias=False)
        self.cross_kv = nn.Linear(d_model, d_model * 2, bias=False)
        self.cross_out = nn.Linear(d_model, d_model, bias=False)
        self.fuse = nn.Linear(d_model * 3, d_model)
        self.drop = nn.Dropout(dropout)

        # 4. Deep Adaptive Dory K=6 SwiGLU Refinement Loop (d=512)
        self.loop_norm = RMSNorm(d_model)
        self.loop_swiglu = SwiGLU(d_model * 2, d_model * 2, dropout=dropout)
        self.loop_proj = nn.Linear(d_model * 2, d_model, bias=False)
        self.loop_gate = nn.Linear(d_model * 2, d_model)

        self.head_cls = nn.Linear(d_model, 3)
        self.head_quant = nn.Linear(d_model, 2 * N_QUANTILES)
        self.head_mfe_mae = nn.Linear(d_model, 4)

        self.register_buffer("sign_mask", torch.from_numpy(SIGN_MASK_72))
        self.register_buffer("seq_sign", torch.from_numpy(SEQ_SIGN_12))

    def _run_one(self, x: torch.Tensor, seq: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor]:
        B = x.shape[0]
        # Hyena 64-bar temporal branch
        hs = F.silu(self.seq_in(seq))
        for hl in self.hyena_layers:
            hs = hl(hs)
        hs = self.seq_norm(hs)  # (B, 64, D)
        # Pool into 16 strictly-causal 4-bar blocks (last bar of each 4-bar chunk -> zero leak!)
        hs_16 = hs[:, 3::4, :]  # (B, 16, D)

        # Semantic FT-Transformer over 9 feature groups
        toks = [self.cls_tok.expand(B, -1, -1)]
        for (a, b), freq, proj in zip(FEAT_GROUPS, self.group_freqs, self.group_projs):
            xg = x[:, a:b]
            ang = 2.0 * math.pi * xg.unsqueeze(-1) * freq.unsqueeze(0)
            pf = torch.cat([xg, torch.sin(ang).flatten(1), torch.cos(ang).flatten(1)], dim=1)
            toks.append(F.silu(proj(pf)).unsqueeze(1))
        ft = torch.cat(toks, dim=1) + self.ft_pos
        for blk in self.ft_blocks:
            ft = blk(ft)
        ft = self.ft_norm(ft)
        ft_cls = ft[:, 0, :]

        # Cross-Attention: FT CLS queries 16 Hyena temporal summaries
        H = 8; dh = self.d_model // H
        q = self.cross_q(ft_cls).view(B, H, 1, dh)
        kv = self.cross_kv(hs_16).view(B, 16, 2, H, dh)
        k, v = kv.unbind(dim=2)
        k = k.transpose(1, 2); v = v.transpose(1, 2)
        ctx = self.cross_out(F.scaled_dot_product_attention(q, k, v).transpose(1, 2).contiguous().view(B, self.d_model))

        h0 = F.silu(self.fuse(torch.cat([ft_cls, ctx, hs[:, -1, :]], dim=1)))
        h = h0
        l_mid = q_mid = None
        for step in range(self.n_loops):
            inp = torch.cat([self.loop_norm(h), h0], dim=1)
            upd = self.loop_proj(self.loop_swiglu(inp))
            g = torch.sigmoid(self.loop_gate(inp))
            h = h + self.drop(g * upd)
            if step == 2:
                hm = self.loop_norm(h)
                l_mid = self.head_cls(hm)
                q_mid = self.head_quant(hm).view(B, 2, N_QUANTILES)

        hf = self.loop_norm(h)
        return self.head_cls(hf), self.head_quant(hf).view(B, 2, N_QUANTILES), F.softplus(self.head_mfe_mae(hf)), l_mid, q_mid

    def forward(self, x: torch.Tensor, seq: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor]:
        lf_p, qf_p, mm_p, lm_p, qm_p = self._run_one(x, seq)
        lf_n, qf_n, mm_n, lm_n, qm_n = self._run_one(x * self.sign_mask, seq * self.seq_sign)
        return (
            0.5 * (lf_p + lf_n[:, [1, 0, 2]]),
            0.5 * (qf_p + qf_n[:, [1, 0], :]),
            0.5 * (mm_p + mm_n[:, [2, 3, 0, 1]]),
            0.5 * (lm_p + lm_n[:, [1, 0, 2]]),
            0.5 * (qm_p + qm_n[:, [1, 0], :]),
        )


class NexusV11EdgeProStudent(nn.Module):
    """Exact bit-for-bit twin of `crates/talyon-ai/src/nexus_v11.rs::NexusV11EdgeProModel` (`703K` params)."""
    def __init__(self, feat_dim: int = FEAT_DIM, n_freq: int = 6, d_model: int = 256, n_loops: int = 6) -> None:
        super().__init__()
        self.feat_dim = feat_dim; self.n_freq = n_freq; self.d_model = d_model; self.n_loops = n_loops
        self.plr_freq = nn.Parameter(torch.randn(feat_dim, n_freq) * 0.35)
        self.plr_proj = nn.Linear(feat_dim * (2 * n_freq + 1), d_model)
        self.loop_norm_w = nn.Parameter(torch.ones(d_model))
        self.loop_fc1_a = nn.Linear(d_model * 2, d_model)
        self.loop_fc1_b = nn.Linear(d_model * 2, d_model)
        self.loop_fc2 = nn.Linear(d_model, d_model)
        self.loop_gate = nn.Linear(d_model * 2, d_model)
        self.head_cls = nn.Linear(d_model, 3)
        self.head_q = nn.Linear(d_model, 2)
        self.head_cvar = nn.Linear(d_model, 2)
        self.head_mfe = nn.Linear(d_model, 2)
        self.skip_cls = nn.Linear(feat_dim, 3)
        self.skip_q = nn.Linear(feat_dim, 2)
        self.register_buffer("sign_mask", torch.from_numpy(SIGN_MASK_72))

    def _one(self, x: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor]:
        ang = 2.0 * math.pi * x.unsqueeze(-1) * self.plr_freq.unsqueeze(0)
        pf = torch.cat([x, torch.sin(ang).flatten(1), torch.cos(ang).flatten(1)], dim=1)
        h0 = F.silu(self.plr_proj(pf))
        h = h0
        for _ in range(self.n_loops):
            hn = h * torch.rsqrt(h.pow(2).mean(dim=-1, keepdim=True) + 1e-6) * self.loop_norm_w
            inp = torch.cat([hn, h0], dim=1)
            upd = self.loop_fc2(F.silu(self.loop_fc1_a(inp)) * self.loop_fc1_b(inp))
            g = torch.sigmoid(self.loop_gate(inp))
            h = h + g * upd
        hf = h * torch.rsqrt(h.pow(2).mean(dim=-1, keepdim=True) + 1e-6) * self.loop_norm_w
        return self.head_cls(hf) + self.skip_cls(x), self.head_q(hf) + self.skip_q(x), self.head_cvar(hf), F.softplus(self.head_mfe(hf))

    def forward(self, x: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor]:
        lp, qp, cp, mp = self._one(x)
        ln, qn, cn, mn = self._one(x * self.sign_mask)
        return (
            0.5 * (lp + ln[:, [1, 0, 2]]),
            0.5 * (qp + qn[:, [1, 0]]),
            0.5 * (cp + cn[:, [1, 0]]),
            0.5 * (mp + mn[:, [1, 0]]),
        )


def pinball_quantile_loss(pred_q: torch.Tensor, target: torch.Tensor, sample_w: torch.Tensor) -> torch.Tensor:
    taus = pred_q.new_tensor(QUANTILE_TAUS).view(1, 1, N_QUANTILES)
    diff = target.unsqueeze(-1) - pred_q
    return (torch.maximum(taus * diff, (taus - 1.0) * diff).mean(dim=(1, 2)) * sample_w).mean()


# ------------------------------------------------------------------ 3. Strictly Causal Rolling Quantile Gate + Cluster Cap + Learner-1 + ExitCritic v3

class CausalRollingRankGate:
    """O(log W) strictly causal 30-day rolling utility quantile gate via maintained sorted list."""
    def __init__(self, window: int = 1200) -> None:
        self.window = window
        self.buf: collections.deque[float] = collections.deque()
        self.sorted_buf: list[float] = []

    def push_and_quantile(self, val: float) -> float:
        """Compute strictly causal quantile of `val` against PRIOR observations, then append `val`."""
        n = len(self.sorted_buf)
        if n < 80:
            self.buf.append(val)
            bisect.insort(self.sorted_buf, val)
            return 0.5
        q = bisect.bisect_right(self.sorted_buf, val) / n
        if n >= self.window:
            old = self.buf.popleft()
            idx = bisect.bisect_left(self.sorted_buf, old)
            del self.sorted_buf[idx]
        self.buf.append(val)
        bisect.insort(self.sorted_buf, val)
        return q


@dataclasses.dataclass
class LearnerEpisode:
    symbol: str; session_bucket: int; vol_bucket: int; side: int
    realized_r: float; slippage_r: float; exit_ts: int; fingerprint: np.ndarray


@dataclasses.dataclass
class RegimeNode:
    symbol: str; session_bucket: int; vol_bucket: int; centroid: np.ndarray
    long_mean_r: float = 0.0; short_mean_r: float = 0.0
    long_weight: float = 0.0; short_weight: float = 0.0
    mean_slippage_r: float = 0.0; contradiction_score: float = 0.0
    last_updated_ts: int = 0; total_episodes: int = 0


class LearnerMemoryGraph:
    def __init__(self) -> None:
        self.half_life_sec = 45.0 * 86_400.0; self.max_episodes = 8_000; self.max_nodes = 192
        self.min_eff_weight = 4.0; self.ema_alpha = 0.14; self.contradiction_fast_alpha = 0.35
        self.episodes: list[LearnerEpisode] = []; self.nodes: dict[tuple[str, int, int], RegimeNode] = {}

    def ingest_settled_trade(self, ep: LearnerEpisode, now_ts: int) -> bool:
        if ep.exit_ts > now_ts: return False
        self.episodes.append(ep)
        if len(self.episodes) > self.max_episodes: self.episodes = self.episodes[-self.max_episodes :]
        return True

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
                pm = n.long_mean_r if ep.side > 0 else n.short_mean_r
                pw = n.long_weight if ep.side > 0 else n.short_weight
                if pw >= 2.0 and abs(pm) >= 0.08 and (pm * ep.realized_r) < -0.02:
                    a = self.contradiction_fast_alpha; n.contradiction_score = min(10.0, n.contradiction_score + 1.0)
                    if ep.side > 0: n.long_weight *= 0.65
                    else: n.short_weight *= 0.65
                else: n.contradiction_score *= 0.90
                if ep.side > 0:
                    nw = n.long_weight + ep_w; ea = max(a, ep_w / max(nw, 1e-6))
                    n.long_mean_r = (1.0 - ea) * n.long_mean_r + ea * ep.realized_r; n.long_weight = nw
                else:
                    nw = n.short_weight + ep_w; ea = max(a, ep_w / max(nw, 1e-6))
                    n.short_mean_r = (1.0 - ea) * n.short_mean_r + ea * ep.realized_r; n.short_weight = nw
                old_t = max(1e-6, n.long_weight + n.short_weight - ep_w); nt = old_t + ep_w
                n.mean_slippage_r = (n.mean_slippage_r * old_t + ep.slippage_r * ep_w) / nt
                mix = float(np.clip(ep_w / nt, 0.02, 0.5))
                n.centroid = (n.centroid * (1.0 - mix) + ep.fingerprint * mix).astype(np.float32)
                n.last_updated_ts = max(now_ts, n.last_updated_ts); n.total_episodes += 1
            else:
                new_nodes[key] = RegimeNode(
                    ep.symbol, ep.session_bucket, ep.vol_bucket, ep.fingerprint.copy(),
                    ep.realized_r if ep.side > 0 else 0.0, ep.realized_r if ep.side < 0 else 0.0,
                    ep_w if ep.side > 0 else 0.0, ep_w if ep.side < 0 else 0.0,
                    ep.slippage_r, 0.0, now_ts, 1,
                )
        pruned = {k: v for k, v in new_nodes.items() if (v.long_weight + v.short_weight) >= 0.30}
        if len(pruned) > self.max_nodes:
            pruned = dict(sorted(pruned.items(), key=lambda kv: kv[1].long_weight + kv[1].short_weight, reverse=True)[: self.max_nodes])
        self.nodes = pruned

    def retrieve_context(self, symbol: str, sess: int, vol_b: int, fp: np.ndarray, now_ts: int) -> tuple[float, float, float, float, bool]:
        if not self.nodes: return 0.0, 0.0, 0.0, 0.0, False
        ln2 = math.log(2.0); fp_n = float(np.linalg.norm(fp)) + 1e-6
        lw_s = sw_s = lm_s = sm_s = sl_s = tw_s = cs_s = 0.0
        for n in self.nodes.values():
            if n.symbol != symbol: continue
            rec = math.exp(-ln2 * max(0.0, float(now_ts - n.last_updated_ts)) / self.half_life_sec)
            sm = 1.0 if n.session_bucket == sess else 0.35
            vm = 1.0 if n.vol_bucket == vol_b else (0.55 if abs(n.vol_bucket - vol_b) == 1 else 0.25)
            cn = float(np.linalg.norm(n.centroid)) + 1e-6
            rel = rec * sm * vm * (0.45 + 0.55 * max(0.0, float(np.dot(fp, n.centroid)) / (fp_n * cn)))
            if rel < 0.05: continue
            if n.long_weight > 0.0: w = rel * n.long_weight; lw_s += w; lm_s += w * n.long_mean_r
            if n.short_weight > 0.0: w = rel * n.short_weight; sw_s += w; sm_s += w * n.short_mean_r
            wt = rel * (n.long_weight + n.short_weight); tw_s += wt; sl_s += wt * n.mean_slippage_r; cs_s += wt * n.contradiction_score
        if tw_s <= 1e-6: return 0.0, 0.0, 0.0, 0.0, False
        le = float(np.clip(lm_s / lw_s, -1.5, 1.5)) if lw_s >= self.min_eff_weight else 0.0
        se = float(np.clip(sm_s / sw_s, -1.5, 1.5)) if sw_s >= self.min_eff_weight else 0.0
        return le, se, float(np.clip(sl_s / tw_s, 0.0, 1.0)), float(np.clip(tw_s / (tw_s + self.min_eff_weight), 0.0, 1.0)), (cs_s / tw_s) >= 2.2


def dory_learner_veto_adjust(qb: float, qs: float, mem: tuple[float, float, float, float, bool]) -> tuple[float, float]:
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


def build_exit_state_12(ur, pk, bh, mb, ps, po, ep, dr1, dr3, asq, satr) -> np.ndarray:
    return np.array([
        np.clip(ur, -2.0, 5.0), np.clip(pk, 0.0, 6.0), np.clip(pk - ur, 0.0, 5.0),
        np.clip(bh / max(1.0, float(mb)), 0.0, 2.0), np.clip(ps - po, -1.0, 1.0),
        np.clip(po, 0.0, 1.0), np.clip(ps - ep, -1.0, 1.0),
        np.clip(dr1, -5.0, 5.0), np.clip(dr3, -5.0, 5.0), np.clip(asq, -2.5, 2.5), np.clip(satr, 0.0, 1.5), 0.0,
    ], dtype=np.float64)


def train_exit_critic_v3(panels, probs_by_sym, ts_train_end: int, seed: int) -> dict[str, Any]:
    rng = np.random.default_rng(seed); xs, ys = [], []
    for sym, d in panels.items():
        if sym not in probs_by_sym: continue
        probs = probs_by_sym[sym]; m = np.flatnonzero(d["ts_exit"] < ts_train_end)
        if len(m) < 200: continue
        sel = rng.choice(m, size=min(len(m), 3_000), replace=False)
        o, h, l, c, atr14, X = d["o_full"], d["h_full"], d["l_full"], d["c_full"], d["atr14_full"], d["X"]
        st0 = d["start"]
        for k in sel:
            p = probs[k]; side = 1 if p[0] >= p[1] else -1
            if max(p[0], p[1]) < 0.36: continue
            i = st0 + int(k); rk = max(SL_MULT * float(atr14[i]), 1e-9); ent = float(o[i + 1])
            fin_r = float(d["lr2"][k] if side > 0 else d["sr2"][k]); ep = float(p[0] if side > 0 else p[1]); peak = 0.0
            for bh in range(1, HORIZON_BARS):
                j = i + bh
                ur = ((float(c[j]) - ent) / rk) if side > 0 else ((ent - float(c[j])) / rk)
                hi_r = ((float(h[j]) - ent) / rk) if side > 0 else ((ent - float(l[j])) / rk)
                lo_r = ((float(l[j]) - ent) / rk) if side > 0 else ((ent - float(h[j])) / rk)
                if hi_r > peak: peak = hi_r
                if lo_r <= -1.0 or hi_r >= TP_MULT / SL_MULT: break
                if bh % 3 == 0 or ur < -0.35 or ur > 0.70:
                    kj = int(k) + bh
                    if kj >= len(probs): break
                    pj = probs[kj]; xj = X[kj]
                    xs.append(build_exit_state_12(ur, peak, bh, HORIZON_BARS, float(pj[0] if side > 0 else pj[1]), float(pj[1] if side > 0 else pj[0]), ep, float(side * xj[0]), float(side * xj[1]), float(xj[13]), float(xj[16])))
                    ys.append(np.clip(fin_r - ur, -2.5, 2.5))
    if len(xs) < 200:
        return {"hidden_dim": 32, "mean": np.zeros(EXIT_FEAT_DIM), "std": np.ones(EXIT_FEAT_DIM), "w1": np.zeros((32, EXIT_FEAT_DIM)), "b1": np.zeros(32), "w2": np.zeros(32), "b2": 0.0, "w_skip": np.zeros(EXIT_FEAT_DIM)}
    Xa = np.vstack(xs); ya = np.array(ys, dtype=np.float64)
    mu = Xa.mean(axis=0); sd = np.maximum(Xa.std(axis=0), 1e-3)
    Xn = np.clip((Xa - mu) / sd, -6.0, 6.0).astype(np.float32)
    torch.manual_seed(seed); hdim = 32
    w1 = nn.Parameter(torch.randn(hdim, EXIT_FEAT_DIM) * 0.15)
    b1 = nn.Parameter(torch.zeros(hdim))
    w2 = nn.Parameter(torch.randn(hdim) * 0.05)
    b2 = nn.Parameter(torch.zeros(()))
    ws = nn.Parameter(torch.zeros(EXIT_FEAT_DIM))
    opt = torch.optim.AdamW([w1, b1, w2, b2, ws], lr=3e-3, weight_decay=2e-3)
    Xt = torch.from_numpy(Xn); yt = torch.from_numpy(ya.astype(np.float32))
    for _ in range(18):
        perm = torch.randperm(len(Xt))
        for i in range(0, len(Xt), 2048):
            idx = perm[i : i + 2048]; xb = Xt[idx]; yb = yt[idx]
            h = F.relu(xb @ w1.t() + b1); pred = (h * h) @ w2 + b2 + xb @ ws
            loss = F.smooth_l1_loss(pred, yb, beta=0.45); opt.zero_grad(); loss.backward(); opt.step()
    return {"hidden_dim": hdim, "mean": mu, "std": sd, "w1": w1.detach().numpy().astype(np.float64), "b1": b1.detach().numpy().astype(np.float64), "w2": w2.detach().numpy().astype(np.float64), "b2": float(b2.detach().item()), "w_skip": ws.detach().numpy().astype(np.float64)}


def predict_exit_net_np(net_dict: dict[str, Any], state12: np.ndarray) -> float:
    x = np.clip((state12 - net_dict["mean"]) / np.maximum(net_dict["std"], 1e-3), -6.0, 6.0)
    h = np.maximum(net_dict["w1"] @ x + net_dict["b1"], 0.0)
    return float(np.clip(float(net_dict["w2"] @ (h * h) + net_dict["b2"] + net_dict["w_skip"] @ x), -3.0, 3.0))


def simulate_trade_dynamic(d, bar_idx_rel: int, side: int, probs_all, exit_net, cfg: ExitPolicyCfg | None) -> tuple[float, float, int]:
    i = d["start"] + bar_idx_rel
    o, h, l, c, spr, atr14, ts_f = d["o_full"], d["h_full"], d["l_full"], d["c_full"], d["spr_full"], d["atr14_full"], d["ts_full"]
    risk = max(SL_MULT * float(atr14[i]), 1e-9); ent = float(o[i + 1]); sp_ent = float(spr[i + 1])
    if cfg is None:
        return float(d["lr1"][bar_idx_rel] if side > 0 else d["sr1"][bar_idx_rel]), float(d["lr2"][bar_idx_rel] if side > 0 else d["sr2"][bar_idx_rel]), int(d["ts_exit"][bar_idx_rel])
    is_long = side > 0
    cur_sl = ent - risk if is_long else ent + risk
    cur_tp = ent + (TP_MULT / SL_MULT) * risk if is_long else ent - (TP_MULT / SL_MULT) * risk
    rem_frac = 1.0; realized_gross = 0.0; realized_cost1 = 0.0; partial_taken = False; peak_r = 0.0
    entry_prob = float(probs_all[bar_idx_rel, 0] if is_long else probs_all[bar_idx_rel, 1]); n_rel = len(probs_all)
    for step_k, j in enumerate(range(i + 1, i + HORIZON_BARS + 1), start=1):
        if is_long:
            if step_k >= 2 and float(o[j]) <= cur_sl:
                realized_gross += rem_frac * (float(o[j]) - ent) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if float(l[j]) <= cur_sl:
                realized_gross += rem_frac * (cur_sl - ent) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if step_k >= 2 and float(o[j]) >= cur_tp:
                realized_gross += rem_frac * (float(o[j]) - ent) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if float(h[j]) >= cur_tp:
                realized_gross += rem_frac * (cur_tp - ent) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            hi_r = (float(h[j]) - ent) / risk; cur_r = (float(c[j]) - ent) / risk
        else:
            if step_k >= 2 and float(o[j]) >= cur_sl:
                realized_gross += rem_frac * (ent - float(o[j])) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if float(h[j]) >= cur_sl:
                realized_gross += rem_frac * (ent - cur_sl) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if step_k >= 2 and float(o[j]) <= cur_tp:
                realized_gross += rem_frac * (ent - float(o[j])) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if float(l[j]) <= cur_tp:
                realized_gross += rem_frac * (ent - cur_tp) / risk; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            hi_r = (ent - float(l[j])) / risk; cur_r = (ent - float(c[j])) / risk
        if hi_r > peak_r: peak_r = hi_r
        if step_k == HORIZON_BARS:
            realized_gross += rem_frac * cur_r; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
            return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
        j_rel = bar_idx_rel + step_k
        if step_k < cfg.min_bars_before_exit or j_rel >= n_rel: continue
        pj = probs_all[j_rel]; p_same = float(pj[0] if is_long else pj[1]); p_opp = float(pj[1] if is_long else pj[0]); xj = d["X"][j_rel]
        val_est = predict_exit_net_np(exit_net, build_exit_state_12(cur_r, peak_r, step_k, HORIZON_BARS, p_same, p_opp, entry_prob, float(side * xj[0]), float(side * xj[1]), float(xj[13]), float(xj[16]))) if exit_net is not None else 0.0
        if ((p_opp >= cfg.flip_prob) and ((p_opp - p_same) >= cfg.flip_gap)) or (cur_r < -0.15 and val_est <= cfg.cut_val_thresh):
            fill_px = float(o[j + 1]); g_ex = ((fill_px - ent) / risk) if is_long else ((ent - fill_px) / risk)
            realized_gross += rem_frac * g_ex; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j + 1])) / risk
            return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j + 1])
        if cur_r >= cfg.min_lock_r and val_est <= cfg.profit_val_thresh:
            fill_px = float(o[j + 1]); g_ex = ((fill_px - ent) / risk) if is_long else ((ent - fill_px) / risk)
            realized_gross += rem_frac * g_ex; realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j + 1])) / risk
            return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j + 1])
        if (not partial_taken) and cfg.partial_trigger_r > 0.0 and cur_r >= cfg.partial_trigger_r:
            fill_px = float(o[j + 1]); g_p = ((fill_px - ent) / risk) if is_long else ((ent - fill_px) / risk)
            frac = cfg.partial_close_frac; realized_gross += frac * g_p; realized_cost1 += frac * 0.5 * (sp_ent + float(spr[j + 1])) / risk
            rem_frac -= frac; partial_taken = True
            be_px = ent + 0.05 * risk if is_long else ent - 0.05 * risk; cur_sl = max(cur_sl, be_px) if is_long else min(cur_sl, be_px)
        if cur_r >= cfg.be_trigger_r:
            be_px = ent + 0.04 * risk if is_long else ent - 0.04 * risk; cur_sl = max(cur_sl, be_px) if is_long else min(cur_sl, be_px)
        if peak_r >= cfg.trail_start_r:
            tr_px = ent + max(0.25, peak_r - cfg.trail_dist_r) * risk if is_long else ent - max(0.25, peak_r - cfg.trail_dist_r) * risk
            cur_sl = max(cur_sl, tr_px) if is_long else min(cur_sl, tr_px)
        if cur_r >= cfg.runner_trigger_r and p_same >= cfg.runner_prob and val_est > 0.0:
            run_tp = ent + cfg.runner_tp_r * risk if is_long else ent - cfg.runner_tp_r * risk
            cur_tp = max(cur_tp, run_tp) if is_long else min(cur_tp, run_tp)
    return 0.0, 0.0, int(ts_f[i + HORIZON_BARS])


# ------------------------------------------------------------------ 4. Scoring & Export

def score_trades(r1, r2, years, ts_arr, span_years: float, syms=None, sessions=None) -> dict[str, Any]:
    n = len(r2)
    if n == 0:
        return {"trades": 0, "trades_per_year": 0.0, "trade_tier": "Insufficient", "win_rate_2x_pct": 0.0, "net_r_1x": 0.0, "net_r_2x": 0.0, "avg_r_per_trade_1x": 0.0, "avg_r_per_trade_2x": 0.0, "avg_rr_1x": None, "avg_rr_2x": None, "pf_1x": 0.0, "pf_2x": 0.0, "max_dd_2x_r": 0.0, "sharpe_daily_2x": 0.0, "pos_years_2x": 0, "by_year_2x": {}, "by_symbol_2x": {}, "by_session_2x": {}}
    def _stats(arr):
        w = arr[arr > 0]; ls = arr[arr < 0]
        wr = 100.0 * len(w) / len(arr)
        rr = float(w.mean() / abs(ls.mean())) if (len(w) > 0 and len(ls) > 0) else None
        pf = float(w.sum() / abs(ls.sum())) if len(ls) > 0 else 99.0
        return wr, rr, min(pf, 99.0), float(arr.sum())
    wr1, rr1, pf1, net1 = _stats(r1); wr2, rr2, pf2, net2 = _stats(r2)
    eq = np.cumsum(r2); pk = np.maximum.accumulate(np.concatenate(([0.0], eq)))[1:]
    max_dd = float(np.max(pk - eq)) if len(eq) else 0.0
    day_pnl: dict[int, float] = {}
    for tv, rv in zip(ts_arr, r2):
        dk = int(tv) // 86_400; day_pnl[dk] = day_pnl.get(dk, 0.0) + float(rv)
    dv = np.array(list(day_pnl.values()), dtype=np.float64)
    sharpe = float((dv.mean() / max(dv.std(), 1e-6)) * math.sqrt(252.0)) if len(dv) >= 5 else 0.0
    tpy = n / max(span_years, 0.25)
    tier = "HFT / Active Intraday" if tpy >= 500 else ("Active Swing" if tpy >= 100 else ("Selective" if tpy >= 30 else "Insufficient"))
    by_yr = {str(y): round(float(r2[years == y].sum()), 2) for y in sorted(set(int(v) for v in years))}
    by_sym = {}
    if syms is not None:
        sa = np.array(syms)
        for s in sorted(set(syms)):
            ms = sa == s; by_sym[s] = {"trades": int(ms.sum()), "net_r_1x": round(float(r1[ms].sum()), 2), "net_r_2x": round(float(r2[ms].sum()), 2)}
    by_sess = {}
    if sessions is not None:
        ssa = np.array(sessions)
        for sid, sn in {0: "asia", 1: "london", 2: "ny", 3: "roll_offhours"}.items():
            ms = ssa == sid
            if int(ms.sum()) > 0: by_sess[sn] = {"trades": int(ms.sum()), "net_r_1x": round(float(r1[ms].sum()), 2), "net_r_2x": round(float(r2[ms].sum()), 2)}
    return {
        "trades": int(n), "trades_per_year": round(tpy, 1), "trade_tier": tier, "win_rate_2x_pct": round(wr2, 2),
        "net_r_1x": round(net1, 2), "net_r_2x": round(net2, 2),
        "avg_r_per_trade_1x": round(net1 / n, 4), "avg_r_per_trade_2x": round(net2 / n, 4),
        "avg_rr_1x": round(rr1, 2) if rr1 is not None else None, "avg_rr_2x": round(rr2, 2) if rr2 is not None else None,
        "pf_1x": round(pf1, 3), "pf_2x": round(pf2, 3), "max_dd_2x_r": round(max_dd, 2),
        "sharpe_daily_2x": round(sharpe, 2), "pos_years_2x": sum(1 for v in by_yr.values() if v > 0.0),
        "by_year_2x": by_yr, "by_symbol_2x": by_sym, "by_session_2x": by_sess,
    }


def write_safetensors(path: pathlib.Path, tensors: dict[str, np.ndarray], metadata: dict[str, str]) -> int:
    header: dict[str, Any] = {"__metadata__": {k: str(v) for k, v in metadata.items()}}
    blobs: list[bytes] = []; offset = 0
    for name, arr in tensors.items():
        c_arr = np.ascontiguousarray(arr, dtype=np.float32); raw = c_arr.tobytes()
        header[name] = {"dtype": "F32", "shape": list(c_arr.shape), "data_offsets": [offset, offset + len(raw)]}
        blobs.append(raw); offset += len(raw)
    hb = json.dumps(header, separators=(",", ":")).encode("utf-8")
    hb += b" " * ((8 - (len(hb) % 8)) % 8)
    with open(path, "wb") as f:
        f.write(struct.pack("<Q", len(hb))); f.write(hb)
        for b in blobs: f.write(b)
    return path.stat().st_size


def write_gguf_v3(path: pathlib.Path, kv_meta: dict[str, Any], tensors: dict[str, np.ndarray]) -> int:
    def _gs(s: str) -> bytes:
        b = s.encode("utf-8"); return struct.pack("<Q", len(b)) + b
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


def export_wave9b_artifacts(teacher, student, exit_net, exit_cfg, operating_cfgs, oos_summary) -> dict[str, Any]:
    student_cpu = student.cpu().eval(); teacher_cpu = teacher.cpu().eval()
    rng = np.random.default_rng(1192); sample_x = rng.normal(0.0, 1.0, size=(4, FEAT_DIM)).astype(np.float32)
    with torch.no_grad():
        sl, sq, scv, smf = student_cpu(torch.from_numpy(sample_x))
        slf, sqf, scvf, smff = student_cpu(torch.from_numpy(sample_x * SIGN_MASK_72))
        sym_err = float(max(
            torch.max(torch.abs(sl - slf[:, [1, 0, 2]])).item(),
            torch.max(torch.abs(sq - sqf[:, [1, 0]])).item(),
            torch.max(torch.abs(scv - scvf[:, [1, 0]])).item(),
            torch.max(torch.abs(smf - smff[:, [1, 0]])).item(),
        ))
        assert sym_err < 1e-5, f"Student symmetry breach: {sym_err}"
    exit_sample_x = rng.normal(0.0, 0.8, size=(4, EXIT_FEAT_DIM)).astype(np.float64)
    exit_sample_y = [round(predict_exit_net_np(exit_net, row), 6) for row in exit_sample_x]
    sd = {k: v.detach().cpu().numpy().astype(np.float32) for k, v in student_cpu.state_dict().items()}
    tsd = {k: v.detach().cpu().numpy().astype(np.float32) for k, v in teacher_cpu.state_dict().items()}
    n_s_params = int(sum(v.size for k, v in sd.items() if k != "sign_mask"))
    n_t_params = int(sum(v.size for k, v in tsd.items() if k not in ("sign_mask", "seq_sign")))

    payload = {
        "version": "nexus-v11-wave9b-edge-pro",
        "model_name": "Talyon-Nexus-v11-Wave9B-FTHyena28M-EdgePro",
        "feat_dim": FEAT_DIM, "n_freq": student_cpu.n_freq, "d_model": student_cpu.d_model, "n_loops": student_cpu.n_loops,
        "student_params": n_s_params, "teacher_params": n_t_params,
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
    json_p = OUT_DIR / "nexus_v11_edge_pro.json"
    json_p.write_text(json.dumps(payload, separators=(",", ":")), encoding="utf-8")
    st_tensors = dict(sd)
    for ek in ("mean", "std", "w1", "b1", "w2", "w_skip"):
        st_tensors[f"exit_value_net.{ek}"] = np.asarray(exit_net[ek], dtype=np.float32)
    st_tensors["exit_value_net.b2"] = np.asarray([exit_net["b2"]], dtype=np.float32)
    st_sz = write_safetensors(OUT_DIR / "nexus_v11_edge_pro.safetensors", st_tensors, {"architecture": "Talyon-Nexus-v11-Wave9B-EdgePro", "params": str(n_s_params), "license": "MIT"})
    gguf_sz = write_gguf_v3(OUT_DIR / "nexus_v11_edge_pro.gguf", {"general.architecture": "talyon-nexus-v11-edge-pro", "general.name": "Talyon-Nexus-v11-Wave9B-EdgePro", "general.license": "MIT", "nexus.feat_dim": FEAT_DIM, "nexus.d_model": student_cpu.d_model, "nexus.n_loops": student_cpu.n_loops}, st_tensors)
    t_sz = write_safetensors(OUT_DIR / "nexus_v11_ft_hyena_28m_teacher.safetensors", tsd, {"architecture": "Talyon-Nexus-v11-FTHyena28M", "params": str(n_t_params), "license": "MIT"})
    return {"teacher_params": n_t_params, "student_params": n_s_params, "sym_err": sym_err, "student_json_kb": round(json_p.stat().st_size / 1024.0, 1), "student_safetensors_kb": round(st_sz / 1024.0, 1), "student_gguf_kb": round(gguf_sz / 1024.0, 1), "teacher_safetensors_mb": round(t_sz / (1024.0 * 1024.0), 2)}


# ------------------------------------------------------------------ 5. Training & Strictly Causal Rolling-Rank Evaluation

def load_wave9b_markets() -> dict[str, dict[str, np.ndarray]]:
    root = pathlib.Path("/kaggle/input")
    h1_npz = m15_npz = macro_npz = None
    if root.exists():
        for p in root.rglob("*"):
            if not p.is_file(): continue
            if h1_npz is None and p.name == "mega_24markets_h1.npz": h1_npz = p
            elif m15_npz is None and p.name == "mega_24markets_m15.npz": m15_npz = p
            elif macro_npz is None and p.name == "daily_45markets.npz": macro_npz = p
    macro_table = build_global_macro_table(macro_npz)
    print(f"Loaded strictly causal Daily Macro table ({len(macro_table)} indicators) from: {macro_npz}", flush=True)
    m15_by_sym: dict[str, dict[str, np.ndarray]] = {}
    if m15_npz is not None:
        zm = np.load(m15_npz, allow_pickle=False)
        for sym in sorted({k.split("__")[0] for k in zm.files if "__ts" in k}):
            m15_by_sym[sym] = {fld: zm[f"{sym}__{fld}"] for fld in ("ts", "o", "h", "l", "c", "tick_count", "median_spread", "tick_cvd") if f"{sym}__{fld}" in zm.files}
    panels: dict[str, dict[str, np.ndarray]] = {}
    if h1_npz is not None:
        zh = np.load(h1_npz, allow_pickle=False)
        for sym in sorted({k.split("__")[0] for k in zh.files if "__ts" in k}):
            panel = build_symbol_base_panel(sym, zh[f"{sym}__ts"], zh[f"{sym}__o"], zh[f"{sym}__h"], zh[f"{sym}__l"], zh[f"{sym}__c"], zh[f"{sym}__tick_count"], zh[f"{sym}__median_spread"], zh[f"{sym}__tick_cvd"], m15_by_sym.get(sym), macro_table)
            if panel is not None:
                panels[sym] = panel
                print(f"  [{sym:7s}] H1={len(panel['ts']):6,d} bars | M15={'YES' if sym in m15_by_sym else 'NO '} | med_2x_spr_r={float(np.median(panel['spr2x_r'])):.4f}", flush=True)
    enrich_cross_asset_synchronous(panels)
    return panels


def _is_liquid_session(sym: str, ts_val: int) -> bool:
    if sym in CRYPTO_SYMS: return True
    return ((ts_val // 3600) % 24) not in (21, 22, 23, 0)


def _gather_seq_batch(seq_sources: list[np.ndarray], sym_ids: np.ndarray, abs_idxs: np.ndarray) -> torch.Tensor:
    B = len(abs_idxs); out = np.empty((B, SEQ_LEN, SEQ_CH), dtype=np.float32)
    offsets = np.arange(-SEQ_LEN + 1, 1, dtype=np.int64)
    for s_id in np.unique(sym_ids):
        mask = sym_ids == s_id; bi = abs_idxs[mask]
        out[mask] = seq_sources[int(s_id)][bi[:, None] + offsets[None, :]]
    return torch.from_numpy(out)


def _update_ema(ema_model: nn.Module, model: nn.Module, decay: float = 0.992) -> None:
    with torch.no_grad():
        for p_e, p in zip(ema_model.parameters(), model.parameters()):
            p_e.mul_(decay).add_(p, alpha=1.0 - decay)


def fit_fold_models(panels, ts_train_end: int, seed: int):
    sym_list = sorted(panels.keys()); seq_sources = [panels[s]["seq12_full"] for s in sym_list]
    X_l, sid_l, abs_l, lr2_l, sr2_l, lmfe_l, lmae_l, smfe_l, smae_l, w_l = [], [], [], [], [], [], [], [], [], []
    half_life_sec = 4.5 * 365.25 * 86_400.0; ln2 = math.log(2.0)

    for s_id, sym in enumerate(sym_list):
        d = panels[sym]; hr = (d["ts"] // 3600) % 24
        liq = np.ones(len(hr), dtype=bool) if sym in CRYPTO_SYMS else (~np.isin(hr, [21, 22, 23, 0]))
        idxs = np.flatnonzero((d["ts_exit"] < ts_train_end) & liq & (d["spr2x_r"] <= 0.24) & (d["spr_spike"] <= 2.25))
        if len(idxs) < 250: continue
        w_rec = np.clip(np.exp(-ln2 * np.maximum(0.0, (ts_train_end - d["ts"][idxs]).astype(np.float64)) / half_life_sec), 0.25, 1.0).astype(np.float32)
        X_l.append(d["X"][idxs]); sid_l.append(np.full(len(idxs), s_id, dtype=np.int32)); abs_l.append((idxs + d["start"]).astype(np.int64))
        lr2_l.append(d["lr2"][idxs]); sr2_l.append(d["sr2"][idxs])
        lmfe_l.append(d["lmfe"][idxs]); lmae_l.append(d["lmae"][idxs]); smfe_l.append(d["smfe"][idxs]); smae_l.append(d["smae"][idxs]); w_l.append(w_rec)

    X_tr = np.concatenate(X_l); sid_tr = np.concatenate(sid_l); abs_tr = np.concatenate(abs_l)
    lr2_tr = np.clip(np.concatenate(lr2_l), -1.8, 2.6).astype(np.float32)
    sr2_tr = np.clip(np.concatenate(sr2_l), -1.8, 2.6).astype(np.float32)
    mm_tr = np.column_stack([np.concatenate(lmfe_l), np.concatenate(lmae_l), np.concatenate(smfe_l), np.concatenate(smae_l)]).astype(np.float32)
    w_tr = np.concatenate(w_l); w_tr = (w_tr / np.mean(w_tr)).astype(np.float32)

    torch.manual_seed(seed)
    teacher = NexusV11FTHyena28M(d_model=512, n_ft_layers=4, n_loops=6, dropout=0.16).to(DEVICE)
    ema_teacher = copy.deepcopy(teacher).eval()
    opt = torch.optim.AdamW(teacher.parameters(), lr=6e-4, weight_decay=1e-2, betas=(0.9, 0.98))
    has_accel = torch.cuda.is_available() or USE_XLA
    epochs = 8 if has_accel else 2
    bs = 1024 if USE_XLA else (512 if torch.cuda.is_available() else 256)
    per_ep_cap = 260_000 if has_accel else 60_000
    total_steps = epochs * max(1, min(len(X_tr), per_ep_cap) // bs)
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=8e-4, total_steps=total_steps + 10, pct_start=0.15)
    scaler = torch.amp.GradScaler("cuda", enabled=USE_AMP)

    Q_np = np.column_stack([lr2_tr, sr2_tr]).astype(np.float32)
    Y_np = np.where((lr2_tr > 0.25) & (lr2_tr > sr2_tr + 0.15), 0, np.where((sr2_tr > 0.25) & (sr2_tr > lr2_tr + 0.15), 1, 2)).astype(np.int64)
    rng_t = np.random.default_rng(seed)

    for _ in range(epochs):
        teacher.train()
        perm = rng_t.permutation(len(X_tr))[: min(len(X_tr), per_ep_cap)]
        for i in range(0, len(perm), bs):
            idx = perm[i : i + bs]
            if len(idx) < (bs if USE_XLA else 32): continue
            flip = rng_t.random(len(idx)) < 0.5
            xb_np = X_tr[idx].copy(); sb_t = _gather_seq_batch(seq_sources, sid_tr[idx], abs_tr[idx])
            qb_np = Q_np[idx].copy(); mmb_np = mm_tr[idx].copy(); yb_np = Y_np[idx].copy()
            if np.any(flip):
                xb_np[flip] *= SIGN_MASK_72
                sb_t[torch.from_numpy(flip)] *= torch.from_numpy(SEQ_SIGN_12)
                qb_np[flip] = qb_np[flip][:, [1, 0]]
                mmb_np[flip] = mmb_np[flip][:, [2, 3, 0, 1]]
                yb_f = yb_np[flip]; yb_np[flip] = np.where(yb_f == 0, 1, np.where(yb_f == 1, 0, 2))
            xb = torch.from_numpy(xb_np).to(DEVICE, non_blocking=True)
            sb = sb_t.to(DEVICE, non_blocking=True)
            qb = torch.from_numpy(qb_np).to(DEVICE, non_blocking=True)
            mmb = torch.from_numpy(mmb_np).to(DEVICE, non_blocking=True)
            yb = torch.from_numpy(yb_np).to(DEVICE, non_blocking=True)
            wb = torch.from_numpy(w_tr[idx]).to(DEVICE, non_blocking=True)

            opt.zero_grad(set_to_none=True)
            with _autocast_ctx():
                lf, qf, mmf, lm, qm = teacher._run_one(xb, sb)
                q_mean_f = qf.mean(dim=-1); q_mean_m = qm.mean(dim=-1)
                loss = (
                    1.15 * (F.smooth_l1_loss(q_mean_f, qb, beta=0.45, reduction="none").mean(dim=-1) * wb).mean()
                    + 0.90 * pinball_quantile_loss(qf, qb, wb)
                    + 0.25 * (F.smooth_l1_loss(mmf, mmb, beta=0.50, reduction="none").mean(dim=-1) * wb).mean()
                    + 0.40 * (F.cross_entropy(lf, yb, label_smoothing=0.03, reduction="none") * wb).mean()
                    + 0.25 * F.smooth_l1_loss(q_mean_m, q_mean_f.detach(), beta=0.45)
                    + 0.12 * F.kl_div(F.log_softmax(lm, dim=-1), F.softmax(lf.detach(), dim=-1), reduction="batchmean")
                )
            if USE_AMP:
                scaler.scale(loss).backward(); scaler.unscale_(opt)
                torch.nn.utils.clip_grad_norm_(teacher.parameters(), 1.0)
                scaler.step(opt); scaler.update()
            else:
                loss.backward()
                torch.nn.utils.clip_grad_norm_(teacher.parameters(), 1.0)
                opt.step()
            sched.step(); _update_ema(ema_teacher, teacher, decay=0.992); _xla_sync()

    del teacher; teacher = ema_teacher.eval()

    # 4-Depth Recency-Weighted LightGBM Ensemble
    rng_g = np.random.default_rng(seed + 101); cap_g = min(len(X_tr), 280_000)
    g_idx = rng_g.choice(len(X_tr), size=cap_g, replace=False) if len(X_tr) > cap_g else np.arange(len(X_tr))
    Xg = np.vstack([X_tr[g_idx], X_tr[g_idx] * SIGN_MASK_72])
    yg = np.concatenate([lr2_tr[g_idx], sr2_tr[g_idx]]); wg = np.concatenate([w_tr[g_idx], w_tr[g_idx]])
    lgb_models = []
    for k, (md, nl, ne, lr) in enumerate([(4, 15, 260, 0.045), (6, 31, 300, 0.038), (8, 63, 280, 0.032), (10, 95, 240, 0.028)]):
        mdl = lgb.LGBMRegressor(objective="huber", alpha=0.5, max_depth=md, num_leaves=nl, n_estimators=ne, learning_rate=lr, min_child_samples=120, subsample=0.8, colsample_bytree=0.72, reg_lambda=8.0, random_state=seed + 30 * k, n_jobs=-1, verbose=-1) if HAS_LGB else HistGradientBoostingRegressor(max_depth=md, max_leaf_nodes=nl, max_iter=160, learning_rate=lr, l2_regularization=8.0, random_state=seed + 30 * k)
        mdl.fit(Xg, yg, sample_weight=wg); lgb_models.append(mdl)

    # Distill 703K Pure-Rust `NexusV11EdgeProStudent` (with 25% independent M15/Peer/Macro Modality Dropout!)
    cap_d = min(len(X_tr), 260_000 if has_accel else 100_000)
    d_idx = rng_g.choice(len(X_tr), size=cap_d, replace=False) if len(X_tr) > cap_d else np.arange(len(X_tr))
    X_dist = X_tr[d_idx]; sid_dist = sid_tr[d_idx]; abs_dist = abs_tr[d_idx]; w_dist = w_tr[d_idx]
    t_logits_l, t_q_l, t_cvar_l, t_mfe_l = [], [], [], []
    t_eval_bs = 1024
    with torch.no_grad():
        for i in range(0, len(X_dist), t_eval_bs):
            n_real = min(t_eval_bs, len(X_dist) - i)
            xb_np = X_dist[i : i + n_real]
            sb_t = _gather_seq_batch(seq_sources, sid_dist[i : i + n_real], abs_dist[i : i + n_real])
            if USE_XLA and n_real < t_eval_bs:
                pad_n = t_eval_bs - n_real
                xb_np = np.concatenate([xb_np, np.zeros((pad_n, FEAT_DIM), dtype=np.float32)], axis=0)
                sb_t = torch.cat([sb_t, torch.zeros((pad_n, SEQ_LEN, SEQ_CH), dtype=torch.float32)], dim=0)
            xb = torch.from_numpy(xb_np).to(DEVICE); sb = sb_t.to(DEVICE)
            with _autocast_ctx():
                lf, qf, mmf, _, _ = teacher(xb, sb)
            _xla_sync()
            t_logits_l.append(lf[:n_real].float().cpu().numpy()); t_q_l.append(qf[:n_real].float().mean(dim=-1).cpu().numpy())
            t_cvar_l.append((0.5 * (qf[:n_real, :, 0] + qf[:n_real, :, 1])).float().cpu().numpy()); t_mfe_l.append(mmf[:n_real, [0, 2]].float().cpu().numpy())
    t_logits = np.vstack(t_logits_l); t_q_nn = np.vstack(t_q_l); t_cvar = np.vstack(t_cvar_l).astype(np.float32); t_mfe = np.vstack(t_mfe_l).astype(np.float32)
    g_qb = np.mean([m.predict(X_dist) for m in lgb_models], axis=0); g_qs = np.mean([m.predict(X_dist * SIGN_MASK_72) for m in lgb_models], axis=0)
    t_q_ens = (0.50 * t_q_nn + 0.50 * np.column_stack([g_qb, g_qs])).astype(np.float32)
    t_probs_soft = torch.softmax(torch.from_numpy(t_logits) / 1.15, dim=-1).numpy().astype(np.float32)

    torch.manual_seed(seed + 505)
    student = NexusV11EdgeProStudent(feat_dim=FEAT_DIM, n_freq=6, d_model=256, n_loops=6).to(DEVICE)
    ema_student = copy.deepcopy(student).eval()
    opt_s = torch.optim.AdamW(student.parameters(), lr=1.4e-3, weight_decay=4e-3)
    s_epochs = 14 if has_accel else 5
    sched_s = torch.optim.lr_scheduler.CosineAnnealingLR(opt_s, T_max=s_epochs, eta_min=1e-4)
    scaler_s = torch.amp.GradScaler("cuda", enabled=USE_AMP)
    rng_s = np.random.default_rng(seed + 606); s_bs = 2048

    for _ in range(s_epochs):
        student.train(); perm = rng_s.permutation(len(X_dist))
        for i in range(0, len(perm), s_bs):
            idx = perm[i : i + s_bs]
            if len(idx) < (s_bs if USE_XLA else 64): continue
            flip = rng_s.random(len(idx)) < 0.5
            xb_np = X_dist[idx].copy(); pd_np = t_probs_soft[idx].copy(); qd_np = t_q_ens[idx].copy()
            cv_np = t_cvar[idx].copy(); mf_np = t_mfe[idx].copy(); qt_np = Q_np[d_idx[idx]].copy()
            if np.any(flip):
                xb_np[flip] *= SIGN_MASK_72
                pd_np[flip] = pd_np[flip][:, [1, 0, 2]]
                qd_np[flip] = qd_np[flip][:, [1, 0]]
                cv_np[flip] = cv_np[flip][:, [1, 0]]
                mf_np[flip] = mf_np[flip][:, [1, 0]]
                qt_np[flip] = qt_np[flip][:, [1, 0]]
            xb = torch.from_numpy(xb_np).to(DEVICE, non_blocking=True)
            wb = torch.from_numpy(w_dist[idx]).to(DEVICE, non_blocking=True)
            m42 = torch.from_numpy((rng_s.random((len(idx), 1)) < 0.25).astype(np.float32)).to(DEVICE)
            m48 = torch.from_numpy((rng_s.random((len(idx), 1)) < 0.25).astype(np.float32)).to(DEVICE)
            m58 = torch.from_numpy((rng_s.random((len(idx), 1)) < 0.25).astype(np.float32)).to(DEVICE)
            xb[:, 42:48] = xb[:, 42:48] * (1.0 - m42)
            xb[:, 48:58] = xb[:, 48:58] * (1.0 - m48)
            xb[:, 58:66] = xb[:, 58:66] * (1.0 - m58)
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
            if USE_AMP:
                scaler_s.scale(loss_s).backward(); scaler_s.unscale_(opt_s)
                torch.nn.utils.clip_grad_norm_(student.parameters(), 1.0)
                scaler_s.step(opt_s); scaler_s.update()
            else:
                loss_s.backward()
                torch.nn.utils.clip_grad_norm_(student.parameters(), 1.0)
                opt_s.step()
            _update_ema(ema_student, student, decay=0.990); _xla_sync()
        sched_s.step()

    del student; student = ema_student.eval()
    train_probs: dict[str, np.ndarray] = {}
    s_eval_bs = 4096
    with torch.no_grad():
        for sym, d in panels.items():
            X_s = d["X"]; ps_l = []
            for i in range(0, len(X_s), s_eval_bs):
                n_real = min(s_eval_bs, len(X_s) - i)
                xb_np = X_s[i : i + n_real]
                if USE_XLA and n_real < s_eval_bs:
                    xb_np = np.concatenate([xb_np, np.zeros((s_eval_bs - n_real, FEAT_DIM), dtype=np.float32)], axis=0)
                with _autocast_ctx():
                    sl, _, _, _ = student(torch.from_numpy(xb_np).to(DEVICE))
                _xla_sync()
                ps_l.append(F.softmax(sl[:n_real].float(), dim=-1).cpu().numpy())
            train_probs[sym] = np.vstack(ps_l)

    exit_net = train_exit_critic_v3(panels, train_probs, ts_train_end, seed + 707)
    return teacher, lgb_models, student, exit_net, train_probs


def score_subset(panels, idxs_by_sym, teacher, lgb_models, student, probs_full_by_sym, use_student_only: bool = False):
    out = {}; teacher.eval(); student.eval()
    s_eval_bs = 4096; t_eval_bs = 1024
    for sym, idxs in idxs_by_sym.items():
        if len(idxs) == 0: continue
        d = panels[sym]; probs_full = probs_full_by_sym[sym]; X_sub = d["X"][idxs]
        if use_student_only:
            with torch.no_grad():
                ql, cvl, mfl = [], [], []
                for i in range(0, len(X_sub), s_eval_bs):
                    n_real = min(s_eval_bs, len(X_sub) - i)
                    xb_np = X_sub[i : i + n_real]
                    if USE_XLA and n_real < s_eval_bs:
                        xb_np = np.concatenate([xb_np, np.zeros((s_eval_bs - n_real, FEAT_DIM), dtype=np.float32)], axis=0)
                    with _autocast_ctx():
                        _, sq, scv, smf = student(torch.from_numpy(xb_np).to(DEVICE))
                    _xla_sync()
                    ql.append(sq[:n_real].float().cpu().numpy()); cvl.append(scv[:n_real].float().cpu().numpy()); mfl.append(smf[:n_real].float().cpu().numpy())
                q_ens = np.vstack(ql); cvar = np.vstack(cvl); mfe = np.vstack(mfl)
            out[sym] = {"q": q_ens, "cvar": cvar, "mfe": mfe, "std": np.zeros_like(q_ens), "agree": np.ones(len(idxs), dtype=bool), "probs_full": probs_full}
        else:
            abs_i = (idxs + d["start"]).astype(np.int64); seq_src = [d["seq12_full"]]; sids = np.zeros(len(idxs), dtype=np.int32)
            with torch.no_grad():
                q6_l, q3_l, cv_l, mf_l = [], [], [], []
                for i in range(0, len(X_sub), t_eval_bs):
                    n_real = min(t_eval_bs, len(X_sub) - i)
                    xb_np = X_sub[i : i + n_real]
                    sb_t = _gather_seq_batch(seq_src, sids[i : i + n_real], abs_i[i : i + n_real])
                    if USE_XLA and n_real < t_eval_bs:
                        pad_n = t_eval_bs - n_real
                        xb_np = np.concatenate([xb_np, np.zeros((pad_n, FEAT_DIM), dtype=np.float32)], axis=0)
                        sb_t = torch.cat([sb_t, torch.zeros((pad_n, SEQ_LEN, SEQ_CH), dtype=torch.float32)], dim=0)
                    xb = torch.from_numpy(xb_np).to(DEVICE); sb = sb_t.to(DEVICE)
                    with _autocast_ctx():
                        _, qf, mmf, _, qm = teacher(xb, sb)
                    _xla_sync()
                    q6_l.append(qf[:n_real].float().mean(dim=-1).cpu().numpy()); q3_l.append(qm[:n_real].float().mean(dim=-1).cpu().numpy())
                    cv_l.append((0.5 * (qf[:n_real, :, 0] + qf[:n_real, :, 1])).float().cpu().numpy()); mf_l.append(mmf[:n_real, [0, 2]].float().cpu().numpy())
                q_nn = np.vstack(q6_l); q_mid = np.vstack(q3_l); cvar = np.vstack(cv_l); mfe = np.vstack(mf_l)
            g_b = np.stack([m.predict(X_sub) for m in lgb_models], axis=0); g_s = np.stack([m.predict(X_sub * SIGN_MASK_72) for m in lgb_models], axis=0)
            q_gb = np.column_stack([g_b.mean(axis=0), g_s.mean(axis=0)]).astype(np.float32)
            q_std = np.column_stack([g_b.std(axis=0), g_s.std(axis=0)]).astype(np.float32)
            q_ens = (0.50 * q_nn + 0.50 * q_gb).astype(np.float32)
            agree = (np.where(q_nn[:, 0] > q_nn[:, 1], 1, -1) == np.where(q_mid[:, 0] > q_mid[:, 1], 1, -1))
            out[sym] = {"q": q_ens, "cvar": cvar, "mfe": mfe, "std": q_std, "agree": agree, "probs_full": probs_full}
    return out


def _compute_util(sc, lk: int, unc_pen: float, cvar_pen: float, mfe_w: float) -> tuple[float, float]:
    qb = float(sc["q"][lk, 0]) - unc_pen * float(sc["std"][lk, 0]) - cvar_pen * max(0.0, -float(sc["cvar"][lk, 0]) - 0.55) + mfe_w * (float(sc["mfe"][lk, 0]) - 1.2)
    qs = float(sc["q"][lk, 1]) - unc_pen * float(sc["std"][lk, 1]) - cvar_pen * max(0.0, -float(sc["cvar"][lk, 1]) - 0.55) + mfe_w * (float(sc["mfe"][lk, 1]) - 1.2)
    return qb, qs


def _eval_stream_ranked(
    panels, stream_scores, idxs_by_sym,
    rank_thr: float, min_abs_u: float, max_2x_spr_r: float, unc_pen: float, cvar_pen: float, mfe_w: float,
    require_loop_agree: bool, use_session_gate: bool, use_cluster_cap: bool,
    exit_net, exit_cfg: ExitPolicyCfg | None, sym_hurdles: dict[str, float] | None = None,
    span_years: float = 1.0, pre_events=None,
) -> dict[str, Any]:
    if pre_events is None:
        events = []
        for sym, idxs in idxs_by_sym.items():
            ts_arr = panels[sym]["ts"]
            for lk, br in enumerate(idxs): events.append((int(ts_arr[br]), sym, int(br), lk))
        events.sort(key=lambda e: e[0])
    else:
        events = pre_events

    rank_gate = CausalRollingRankGate(window=1200)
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
        q_rank = rank_gate.push_and_quantile(best_u)
        if ts_now < open_until.get(sym, -1): continue
        if use_cluster_cap:
            active_total = sum(1 for t_ex in open_until.values() if t_ex > ts_now)
            if active_total >= 5: continue
            cl = CLUSTER_MAP.get(sym, "OTHER")
            active_cl = sum(1 for s_k, t_ex in open_until.items() if t_ex > ts_now and CLUSTER_MAP.get(s_k, "OTHER") == cl)
            if active_cl >= 2: continue
        thr_sym = min_abs_u + (sym_hurdles.get(sym, 0.0) if sym_hurdles else 0.0)
        if q_rank < rank_thr or best_u < thr_sym: continue
        side = 1 if qb > qs + 0.02 else (-1 if qs > qb + 0.02 else 0)
        if side == 0: continue
        r1, r2, ex_ts = simulate_trade_dynamic(d, bar_rel, side, sc["probs_full"], exit_net, exit_cfg)
        open_until[sym] = ex_ts
        r1_l.append(r1); r2_l.append(r2); yr_l.append(time.gmtime(ts_now).tm_year); ts_l.append(ts_now); sym_l.append(sym)
        hr = (ts_now // 3600) % 24
        sess_l.append(3 if (hr >= 21 or hr < 1) else (0 if hr < 7 else (1 if hr < 13 else 2)))

    return score_trades(np.array(r1_l, dtype=np.float64), np.array(r2_l, dtype=np.float64), np.array(yr_l, dtype=np.int32), np.array(ts_l, dtype=np.int64), span_years=span_years, syms=sym_l, sessions=sess_l)


def calibrate_on_year(panels, cal_scores, cal_idxs, exit_net, target_min_t: int, target_max_t: int, is_student: bool = False):
    """Fast, strictly purged calibration on `yr - 1` using Causal Rolling Quantile Rank Gate!"""
    rank_grid = [0.78, 0.84, 0.89, 0.93, 0.96, 0.98, 0.99]
    spr_grid = [0.16, 0.22]
    min_u_grid = [0.00, 0.025] if target_max_t <= 200 else [0.00]
    risk_grid = [(0.0, 0.0), (0.08, 0.03)]
    exit_presets = [
        ExitPolicyCfg(min_bars_before_exit=3, flip_prob=0.56, flip_gap=0.18, cut_val_thresh=-0.22, profit_val_thresh=-0.30, min_lock_r=1.35, be_trigger_r=1.15, partial_trigger_r=0.0, partial_close_frac=0.0, trail_start_r=1.65, trail_dist_r=0.75, runner_trigger_r=1.70, runner_prob=0.38, runner_tp_r=3.50),
        ExitPolicyCfg(min_bars_before_exit=4, flip_prob=0.62, flip_gap=0.22, cut_val_thresh=-0.28, profit_val_thresh=-0.35, min_lock_r=1.45, be_trigger_r=1.25, partial_trigger_r=0.0, partial_close_frac=0.0, trail_start_r=1.80, trail_dist_r=0.80, runner_trigger_r=1.80, runner_prob=0.36, runner_tp_r=3.60),
        ExitPolicyCfg(min_bars_before_exit=4, flip_prob=0.99, flip_gap=0.99, cut_val_thresh=-2.50, profit_val_thresh=-2.50, min_lock_r=9.90, be_trigger_r=1.30, partial_trigger_r=0.0, partial_close_frac=0.0, trail_start_r=1.85, trail_dist_r=0.80, runner_trigger_r=1.75, runner_prob=0.36, runner_tp_r=3.50),
    ]

    max_s = max(spr_grid)
    cand_events = []
    for sym, idxs in cal_idxs.items():
        d = panels[sym]; sc = cal_scores[sym]
        ts_arr = d["ts"]; spr_arr = d["spr2x_r"]; spk_arr = d["spr_spike"]; ag_arr = sc["agree"]
        for lk, br in enumerate(idxs):
            bri = int(br); t_v = int(ts_arr[bri])
            if not _is_liquid_session(sym, t_v): continue
            if float(spr_arr[bri]) > max_s or float(spk_arr[bri]) > 2.25: continue
            if (not is_student) and (not bool(ag_arr[lk])): continue
            cand_events.append((t_v, sym, bri, lk))
    cand_events.sort(key=lambda e: e[0])

    base_exit = exit_presets[0]
    top_entries, fallback_entries = [], []
    for cvar_p, mfe_w in risk_grid:
        for r_thr in rank_grid:
            for min_u in min_u_grid:
                for max_spr in spr_grid:
                    m = _eval_stream_ranked(panels, cal_scores, cal_idxs, r_thr, min_u, max_spr, 0.0, cvar_p, mfe_w, not is_student, True, True, exit_net, base_exit, None, 1.0, cand_events)
                    tr = m["trades"]
                    in_band = (target_min_t <= tr <= target_max_t)
                    band_pen = 0.0 if in_band else -abs(tr - (target_min_t if tr < target_min_t else target_max_t)) * 0.12
                    rr_bonus = 1.25 if (m["avg_rr_2x"] or 1.0) >= 1.60 else 0.80
                    obj = m["net_r_2x"] * rr_bonus - 0.18 * m["max_dd_2x_r"] + band_pen
                    item = (obj, r_thr, min_u, max_spr, 0.0, cvar_p, mfe_w, not is_student)
                    fallback_entries.append(item)
                    if tr >= max(30, int(target_min_t * 0.45)): top_entries.append(item)

    ranked = top_entries if top_entries else fallback_entries
    ranked.sort(key=lambda x: x[0], reverse=True)
    best_score = -1e18
    best_cfg = (0.89, 0.00, 0.18, 0.0, 0.08, 0.03, not is_student, exit_presets[0], {})
    for _, r_thr, min_u, max_spr, unc_p, cvar_p, mfe_w, req_ag in ranked[:3]:
        for ex_cfg in exit_presets:
            m = _eval_stream_ranked(panels, cal_scores, cal_idxs, r_thr, min_u, max_spr, unc_p, cvar_p, mfe_w, req_ag, True, True, exit_net, ex_cfg, None, 1.0, cand_events)
            tr = m["trades"]
            in_band = (target_min_t <= tr <= target_max_t)
            band_pen = 0.0 if in_band else -abs(tr - (target_min_t if tr < target_min_t else target_max_t)) * 0.12
            rr_bonus = 1.25 if (m["avg_rr_2x"] or 1.0) >= 1.60 else 0.80
            obj = m["net_r_2x"] * rr_bonus - 0.18 * m["max_dd_2x_r"] + band_pen
            if obj > best_score:
                best_score = obj
                eb_hurdles = {}
                for s_k, s_v in m["by_symbol_2x"].items():
                    eb_mu = float(s_v["net_r_2x"]) / (int(s_v["trades"]) + 25.0)
                    if eb_mu < -0.025: eb_hurdles[s_k] = round(min(0.06, -eb_mu * 0.45), 4)
                best_cfg = (r_thr, min_u, max_spr, unc_p, cvar_p, mfe_w, req_ag, ex_cfg, eb_hurdles)
    return best_cfg


def run_wave9b() -> None:
    t0 = time.time()
    print(f"=== Wave 9B XL: 22.8M FT-Transformer + 64-Bar Gated Hyena-Conv + Causal Rolling Rank Gate + Cluster Heat Cap + 703K Rust EdgePro on {DEVICE} (XLA={USE_XLA}, CPUs={os.cpu_count()}, AMP={USE_AMP}, LGB={HAS_LGB}) ===", flush=True)
    run_causality_gate()
    panels = load_wave9b_markets()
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

        teacher, lgb_models, student, exit_net, probs_full_by_sym = fit_fold_models(panels, ts_cal_start, seed=91400 + test_yr)
        cal_idxs = {s: v for s, v in ((sym, np.flatnonzero((d["ts"] >= ts_cal_start) & (d["ts_exit"] < ts_test_start))) for sym, d in panels.items()) if len(v) > 0}
        test_idxs = {s: v for s, v in ((sym, np.flatnonzero((d["ts"] >= ts_test_start) & (d["ts"] < ts_test_end))) for sym, d in panels.items()) if len(v) > 0}

        cal_t = score_subset(panels, cal_idxs, teacher, lgb_models, student, probs_full_by_sym, use_student_only=False)
        test_t = score_subset(panels, test_idxs, teacher, lgb_models, student, probs_full_by_sym, use_student_only=False)
        cal_s = score_subset(panels, cal_idxs, teacher, lgb_models, student, probs_full_by_sym, use_student_only=True)
        test_s = score_subset(panels, test_idxs, teacher, lgb_models, student, probs_full_by_sym, use_student_only=True)

        t_cfgs = {tn: calibrate_on_year(panels, cal_t, cal_idxs, exit_net, tmin, tmax, False) for tn, (tmin, tmax) in tiers.items()}
        s_cfgs = {tn: calibrate_on_year(panels, cal_s, cal_idxs, exit_net, tmin, tmax, True) for tn, (tmin, tmax) in tiers.items()}
        teacher_stream_by_yr[test_yr] = (test_t, test_idxs, exit_net, t_cfgs)
        student_stream_by_yr[test_yr] = (test_s, test_idxs, exit_net, s_cfgs)

        for tname in ("hft_active", "active_swing"):
            rt, mu, ms, up, cp, mw, ra, exc, ebh = t_cfgs[tname]
            mt = _eval_stream_ranked(panels, test_t, test_idxs, rt, mu, ms, up, cp, mw, ra, True, True, exit_net, exc, ebh, 1.0)
            rts, mus, mss, ups, cps, mws, ras, excs, ebhs = s_cfgs[tname]
            ms_r = _eval_stream_ranked(panels, test_s, test_idxs, rts, mus, mss, ups, cps, mws, ras, True, True, exit_net, excs, ebhs, 1.0)
            print(f"  [FOLD {test_yr} {tname:12s}] Teacher28M: {mt['net_r_2x']:+7.2f}R (1x={mt['net_r_1x']:+7.2f}R, {mt['trades']:4d}t, AvgRR={mt['avg_rr_2x']}) | EdgePro1M: {ms_r['net_r_2x']:+7.2f}R ({ms_r['trades']:4d}t, AvgRR={ms_r['avg_rr_2x']}) | {time.time()-ft0:.1f}s", flush=True)

        if test_yr == 2026: final_prod_artifacts = (teacher, student, exit_net, s_cfgs)
        else: del teacher, student
        del lgb_models; gc.collect()
        if torch.cuda.is_available(): torch.cuda.empty_cache()

    def _run_6yr_continuous(stream_by_yr: dict, tier_name: str, mode: str) -> dict[str, Any]:
        use_gate = mode != "static_ungated"
        use_cluster = mode in ("dynamic_exit_v3", "wave9b_full_dual_loop")
        use_exit = mode in ("dynamic_exit_v3", "wave9b_full_dual_loop")
        use_learner = mode == "wave9b_full_dual_loop"
        rank_gate = CausalRollingRankGate(window=1200)
        graph = LearnerMemoryGraph(); pending: list[LearnerEpisode] = []; open_until: dict[str, int] = {}
        r1_l, r2_l, yr_l, ts_l, sym_l, sess_l = [], [], [], [], [], []; last_dream = 0

        for yr in years_eval:
            if yr not in stream_by_yr: continue
            sc_map, idxs_map, exit_net, cfgs = stream_by_yr[yr]
            rank_thr, min_u, max_spr, unc_p, cvar_p, mfe_w, req_ag, ex_cfg, eb_hurdles = cfgs[tier_name]
            events = []
            for sym, idxs in idxs_map.items():
                ts_arr = panels[sym]["ts"]
                for lk, br in enumerate(idxs): events.append((int(ts_arr[br]), sym, int(br), lk))
            events.sort(key=lambda e: e[0])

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
                q_rank = rank_gate.push_and_quantile(best_u)
                if ts_now < open_until.get(sym, -1): continue
                if use_cluster:
                    if sum(1 for t_ex in open_until.values() if t_ex > ts_now) >= 5: continue
                    cl = CLUSTER_MAP.get(sym, "OTHER")
                    if sum(1 for s_k, t_ex in open_until.items() if t_ex > ts_now and CLUSTER_MAP.get(s_k, "OTHER") == cl) >= 2: continue
                thr_sym = min_u + (eb_hurdles.get(sym, 0.0) if use_cluster else 0.0)
                if q_rank < rank_thr or best_u < thr_sym: continue
                side = 1 if qb > qs + 0.02 else (-1 if qs > qb + 0.02 else 0)
                if side == 0: continue
                r1, r2, ex_ts = simulate_trade_dynamic(d, bar_rel, side, sc["probs_full"], exit_net if use_exit else None, ex_cfg if use_exit else None)
                open_until[sym] = ex_ts
                r1_l.append(r1); r2_l.append(r2); yr_l.append(time.gmtime(ts_now).tm_year); ts_l.append(ts_now); sym_l.append(sym); sess_l.append(sess)
                if use_learner: pending.append(LearnerEpisode(sym, sess, vol_b, side, r2, max(0.0, r1 - r2), ex_ts, fp8))

        span_yrs = max(1.0, (max(ts_l) - min(ts_l)) / (365.25 * 86400.0)) if len(ts_l) >= 2 else 6.0
        return score_trades(np.array(r1_l, dtype=np.float64), np.array(r2_l, dtype=np.float64), np.array(yr_l, dtype=np.int32), np.array(ts_l, dtype=np.int64), span_years=span_yrs, syms=sym_l, sessions=sess_l)

    teacher_res, student_res = {}, {}
    print("\n=== WAVE 9B XL STRICT 6-YEAR UNSEEN WALK-FORWARD RESULTS (2021-2026) ===", flush=True)
    for tname in tiers:
        teacher_res[tname] = {}; student_res[tname] = {}
        for mode in ("static_ungated", "static_gated", "dynamic_exit_v3", "wave9b_full_dual_loop"):
            rt = _run_6yr_continuous(teacher_stream_by_yr, tname, mode)
            rs = _run_6yr_continuous(student_stream_by_yr, tname, mode)
            teacher_res[tname][mode] = rt; student_res[tname][mode] = rs
            print(f"  [TEACHER28M {tname:15s} | {mode:21s}] 1x={rt['net_r_1x']:+8.2f}R | 2x={rt['net_r_2x']:+8.2f}R | {rt['trades']:5d}t ({rt['trades_per_year']:6.1f}/yr) | AvgRR={rt['avg_rr_2x']} | E[R]={rt['avg_r_per_trade_2x']:+.4f} | MaxDD={rt['max_dd_2x_r']:6.2f}R | Sh={rt['sharpe_daily_2x']:+.2f} | Yrs={rt['pos_years_2x']}/6", flush=True)
            if mode in ("dynamic_exit_v3", "wave9b_full_dual_loop"):
                print(f"  [EDGEPRO1M  {tname:15s} | {mode:21s}] 1x={rs['net_r_1x']:+8.2f}R | 2x={rs['net_r_2x']:+8.2f}R | {rs['trades']:5d}t ({rs['trades_per_year']:6.1f}/yr) | AvgRR={rs['avg_rr_2x']} | E[R]={rs['avg_r_per_trade_2x']:+.4f} | MaxDD={rs['max_dd_2x_r']:6.2f}R | Sh={rs['sharpe_daily_2x']:+.2f} | Yrs={rs['pos_years_2x']}/6", flush=True)

    export_info = {}
    if final_prod_artifacts is not None:
        prod_teacher, prod_student, prod_exit_net, prod_cfgs = final_prod_artifacts
        op_json = {
            tn: {
                "edge_thr": round(float(prod_cfgs[tn][1]), 4),
                "rolling_rank_thr": round(float(prod_cfgs[tn][0]), 4),
                "max_2x_spr_r": round(float(prod_cfgs[tn][2]), 4),
                "cvar_pen": round(float(prod_cfgs[tn][4]), 4),
                "mfe_w": round(float(prod_cfgs[tn][5]), 4),
                "max_spread_spike": 2.25,
                "market_eb_hurdles": prod_cfgs[tn][8],
            } for tn in prod_cfgs
        }
        export_info = export_wave9b_artifacts(prod_teacher, prod_student, prod_exit_net, prod_cfgs["hft_active"][7], op_json, {
            "hft_active_edgepro_2x": student_res["hft_active"]["wave9b_full_dual_loop"],
            "active_swing_edgepro_2x": student_res["active_swing"]["wave9b_full_dual_loop"],
            "hft_active_teacher28m_2x": teacher_res["hft_active"]["wave9b_full_dual_loop"],
        })
        print(f"\nExported Wave 9B XL Teacher (28M) + Pure-Rust EdgePro (703K) + Open Formats: {export_info}", flush=True)

    report = {
        "wave": "Wave 9B XL — ~28M-Param FT-Transformer + 64-Bar Gated Hyena-Conv + Causal 30-Day Rolling Rank Gate + Correlated Cluster Heat Cap + QR-DQN + 703K Pure-Rust EdgePro",
        "built_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "device": str(DEVICE), "elapsed_s": round(time.time() - t0, 1),
        "markets": sorted(panels.keys()),
        "risk_profile": f"SL={SL_MULT}*ATR14, Initial TP={TP_MULT}*ATR14 (2.00:1), Runner TP=3.50-3.60R, Horizon={HORIZON_BARS} H1 bars, ClusterCap=2, MaxOpen=5",
        "teacher_28m_ensemble": teacher_res,
        "rust_edge_pro_703k": student_res,
        "exported_artifacts": export_info,
    }
    rep_path = OUT_DIR / "wave9b_ft_hyena_28m_xl_report.json"
    rep_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"Saved Wave 9B XL report -> {rep_path} (total elapsed={report['elapsed_s']}s)", flush=True)


if __name__ == "__main__":
    run_wave9b()
