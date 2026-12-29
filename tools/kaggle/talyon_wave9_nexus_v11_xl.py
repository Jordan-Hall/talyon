#!/usr/bin/env python3
"""Kaggle GPU Frontier Kernel — Wave 9 XL: Talyon-Nexus-v11-XL (~8.8M-Param Multi-Scale RoPE
Transformer + SwiGLU Mixture-of-Experts + Distributional QR-DQN Critic + MFE/MAE + 45-Market
Strictly Causal Daily Macro + Recency-Weighted Training + ~1.05M-Param Pure-Rust EdgePro Student).

Built directly on Wave 8c's breakthrough (+241.59R 2x, 923/yr, 1.93:1 AvgRR, 6/6 yrs on 97.6K Student)
to scale BOTH model capacity (20x bigger Teacher, 10.7x bigger Pure-Rust Student) and algorithm quality:
  1. 72 Strictly Causal Features (verified 0.00e+00 causality gate before training!):
       - 0..58: Wave 8 MTF (M15+H1+H4+D1) + Cross-Asset Rough-Path Depth-2 Lévy Area + FracDiff d=0.40
       - 58..66: 8 Strictly Causal Global Macro Regime Features from `daily_45markets.npz`
                 (strictly `ts_d1 <= ts_h1 - 86_400`, zero cross-timezone lookahead!):
                 VIX z-score, VIX 5d shock, DXY 5d trend, TNX 10d rate impulse, HYG-TLT credit spread,
                 SPX 10d trend, GOLD-OIL safe-haven spread, 9-market global macro dispersion.
       - 66..72: 6 Unsigned Asset-Class & Microstructure Regime Context Features
                 (FX major, JPY cross, Crypto, Equity Index, Metal/Oil, relative spread liquidity).
  2. 48-Bar x 12-Channel Causal Sequence (2 full trading days, 3x longer than Wave 8's 16 bars!).
  3. Frontier ~8.8M-Param Teacher (`NexusV11MacroMoETransformer`, exact BUY<->SELL sym_err=0.0):
       - Dual-Scale Causal Patch Tokenizer (patch=4 fine + patch=12 swing -> 12 tokens @ d=384)
       - 4-Layer Pre-RMSNorm RoPE Causal Transformer with Sparse SwiGLU MoE (4 routed + 1 shared expert,
         top-2 routing + Switch load-balancing loss)
       - Periodic-Embedding Regime Query -> Sequence Cross-Attention
       - Deep Adaptive Dory K=6 Iterative SwiGLU Refinement with Deep Supervision (K=3 vs K=6 agreement)
       - Distributional QR-DQN 5-Quantile Critic (tau=0.10..0.90) + MFE/MAE Auxiliary Heads!
  4. Algorithmic Upgrades (Zero Benchmaxing — Strict Purged Yearly Walk-Forward):
       - Causal Exponential Recency Weighting (half-life = 4.5 yrs) + Weight EMA (decay=0.995) + fp16 AMP
       - 4-Depth Recency-Weighted Sign-Balanced LightGBM Ensemble (depths 4, 6, 8, 10)
       - Distributional Risk-Adjusted Utility (`Q_2x - lambda_cvar * max(0, -CVaR_25) + beta_mfe * MFE_edge`)
       - Strictly Purged `yr - 1` Empirical Bayes Market-Adaptive Hurdle (zero symbol hardcoding!)
       - Runner-Preserving DoryExitCritic v3 + Strictly Causal Learner-1 Dual-Loop (`exit_ts <= now_ts`).
  5. 10.7x Bigger Pure-Rust EdgePro Student (`NexusV11EdgePro`, ~1.05M params, d=256, K=6 SwiGLU Dory):
       - Distilled with 25% independent modality dropout on M15, Peer, and Macro blocks
       - Exported to `/kaggle/working/`:
         * `wave9_nexus_v11_xl_report.json`
         * `nexus_v11_edge_pro.json` (with embedded `exit_policy`, `market_eb_hurdles`, `parity_sample_*`)
         * `nexus_v11_edge_pro.safetensors` & `nexus_v11_edge_pro.gguf` (GGUF v3)
         * `nexus_v11_xl_teacher.safetensors` (~8.8M-param full Transformer+MoE weights).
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
from sklearn.ensemble import HistGradientBoostingRegressor

warnings.filterwarnings("ignore")

try:
    import lightgbm as lgb
    HAS_LGB = True
except Exception:
    HAS_LGB = False

DEVICE = torch.device("cuda" if torch.cuda.is_available() else "cpu")
USE_AMP = torch.cuda.is_available()

_env_out = os.environ.get("WAVE9_OUT_DIR", "").strip()
if _env_out:
    OUT_DIR = pathlib.Path(_env_out)
    OUT_DIR.mkdir(parents=True, exist_ok=True)
else:
    OUT_DIR = pathlib.Path("/kaggle/working")
    if str(OUT_DIR).startswith("/kaggle") and pathlib.Path("/kaggle").exists():
        OUT_DIR.mkdir(parents=True, exist_ok=True)
    else:
        OUT_DIR = pathlib.Path("build/wave9_local")
        OUT_DIR.mkdir(parents=True, exist_ok=True)

FEAT_DIM = 72
SEQ_LEN = 48
SEQ_CH = 12
EXIT_FEAT_DIM = 12
N_QUANTILES = 5
QUANTILE_TAUS = (0.10, 0.25, 0.50, 0.75, 0.90)

SL_MULT = 1.60
TP_MULT = 3.20       # 2.00:1 initial nominal R:R (extendable to 3.50-3.60R runner!)
HORIZON_BARS = 36    # 36 H1 bars = 1.5 trading days

CRYPTO_SYMS = {"BTCUSD", "ETHUSD", "SOLUSD", "XRPUSD"}
FX_MAJOR_SYMS = {"EURUSD", "GBPUSD", "AUDUSD", "NZDUSD", "USDCHF", "USDCAD", "USDJPY", "EURGBP"}
JPY_CROSS_SYMS = {"USDJPY", "EURJPY", "GBPJPY", "AUDJPY"}
INDEX_SYMS = {"SPX500", "NAS100", "GER40", "US30", "UK100"}
METAL_OIL_SYMS = {"XAUUSD", "XAGUSD", "USOIL"}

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

# Exact BUY <-> SELL sign-equivariance mask over all 72 features (-1 flips on inversion, +1 invariant)
SIGN_MASK_72 = np.array(
    # 0..12 H1 signed
    [-1.0] * 12
    # 12..20 H1 unsigned
    + [1.0] * 8
    # 20..28 H4
    + [-1.0, -1.0, -1.0, -1.0, -1.0, 1.0, -1.0, -1.0]
    # 28..36 D1
    + [-1.0, -1.0, -1.0, -1.0, -1.0, 1.0, -1.0, -1.0]
    # 36..42 FracDiff + LevyVP + Cross-TF
    + [-1.0, -1.0, 1.0, 1.0, 1.0, 1.0]
    # 42..48 M15 intrabar microstructure
    + [-1.0, -1.0, -1.0, -1.0, 1.0, 1.0]
    # 48..58 Cross-asset peer lead-lag + Rough-Path Levy + breadth
    + [-1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, 1.0, 1.0]
    # 58..66 Global Macro Regime (unsigned macro state -> +1.0 sign-invariant!)
    + [1.0] * 8
    # 66..72 Asset-Class & Microstructure Context (unsigned -> +1.0 sign-invariant!)
    + [1.0] * 6,
    dtype=np.float32,
)
assert len(SIGN_MASK_72) == FEAT_DIM

SEQ_SIGN_12 = np.array([-1.0, -1.0, -1.0, -1.0, -1.0, 1.0, 1.0, 1.0, -1.0, -1.0, -1.0, -1.0], dtype=np.float32)
assert len(SEQ_SIGN_12) == SEQ_CH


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
        if k == 0:
            out += w[0] * x
        else:
            out[k:] += w[k] * x[:-k]
    return out


def levy_area_rolling(dx: np.ndarray, dy: np.ndarray, w: int = 8) -> np.ndarray:
    n = len(dx)
    out = np.zeros(n, dtype=np.float64)
    if n <= w:
        return out
    csx = np.concatenate(([0.0], np.cumsum(dx)))
    csy = np.concatenate(([0.0], np.cumsum(dy)))
    csx2 = np.concatenate(([0.0], np.cumsum(dx * dx)))
    csy2 = np.concatenate(([0.0], np.cumsum(dy * dy)))
    area_inc = np.zeros(n, dtype=np.float64)
    for k in range(1, w):
        area_inc[k:] += dx[:-k] * dy[k:] - dy[:-k] * dx[k:]
    cs_a = np.concatenate(([0.0], np.cumsum(area_inc)))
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
    htf_c: list[float] = []
    htf_h: list[float] = []
    htf_l: list[float] = []
    htf_tr: list[float] = []
    cur_b = int(ts[0]) // bucket_sec
    cur_h = float(h[0]); cur_l = float(l[0]); cur_c = float(c[0])
    prev_c = cur_c
    ema20 = cur_c; ema50 = cur_c
    a20 = 2.0 / 21.0; a50 = 2.0 / 51.0

    for i in range(n):
        bi = int(ts[i]) // bucket_sec
        if bi != cur_b:
            tr_p = max(cur_h - cur_l, abs(cur_h - prev_c), abs(cur_l - prev_c))
            htf_c.append(cur_c); htf_h.append(cur_h); htf_l.append(cur_l); htf_tr.append(tr_p)
            ema20 = a20 * cur_c + (1.0 - a20) * ema20
            ema50 = a50 * cur_c + (1.0 - a50) * ema50
            prev_c = cur_c
            cur_b = bi
            cur_h = float(h[i]); cur_l = float(l[i]); cur_c = float(c[i])
        else:
            if h[i] > cur_h: cur_h = float(h[i])
            if l[i] < cur_l: cur_l = float(l[i])
            cur_c = float(c[i])

        m = len(htf_c)
        if m < 2:
            continue
        atr_s = float(np.mean(htf_tr[-14:]))
        atr_l = float(np.mean(htf_tr[-40:])) if m >= 5 else atr_s
        atr_s = max(atr_s, 1e-9); atr_l = max(atr_l, 1e-9)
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


def align_m15_microstructure_causal(
    h1_ts: np.ndarray,
    h1_atr14: np.ndarray,
    m15_dict: dict[str, np.ndarray] | None,
) -> np.ndarray:
    n = len(h1_ts)
    out = np.zeros((n, 6), dtype=np.float64)
    if m15_dict is None or len(m15_dict["ts"]) < 16:
        return out
    mts = m15_dict["ts"].astype(np.int64)
    mh = m15_dict["h"].astype(np.float64)
    ml = m15_dict["l"].astype(np.float64)
    mc = m15_dict["c"].astype(np.float64)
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
        if cnt < 2:
            continue
        atr = max(float(h1_atr14[i]), 1e-9)
        mid_k = a + cnt // 2 - 1
        c_last = float(mc[b - 1])
        late_accel = np.clip((c_last - float(mc[mid_k])) / atr, -4.0, 4.0)
        ofi_first = float(np.sum(mcvd[a : a + cnt // 2]))
        ofi_second = float(np.sum(mcvd[a + cnt // 2 : b]))
        ofi_tot = abs(ofi_first) + abs(ofi_second) + 1e-6
        ofi_flip = np.clip((ofi_second - ofi_first) / ofi_tot, -2.0, 2.0)
        clv_last = np.clip((2.0 * c_last - float(mh[b - 1]) - float(ml[b - 1])) / max(float(mh[b - 1]) - float(ml[b - 1]), 1e-9), -1.0, 1.0)
        lo_all = float(np.min(ml[a:b])); hi_all = float(np.max(mh[a:b]))
        sweep_dir = np.clip(((c_last - lo_all) - (hi_all - c_last)) / atr, -4.0, 4.0)
        vol_surge = np.clip(math.log((float(mv[b - 1]) + 1.0) / (float(np.mean(mv[a:b])) + 1.0)), -3.0, 3.0)
        spr_instab = np.clip((float(np.max(mspr[a:b])) - float(np.min(mspr[a:b]))) / atr, 0.0, 2.0)
        out[i] = (late_accel, ofi_flip, clv_last, sweep_dir, vol_surge, spr_instab)
    return out


def build_global_macro_table(macro_npz_path: pathlib.Path | None) -> dict[str, tuple[np.ndarray, np.ndarray]]:
    """Precompute strictly causal daily macro indicator series from `daily_45markets.npz`.
    Each entry is `(ts_int64, val_float64)` sorted ascending. When aligning to H1 bar `ts_h1`,
    callers MUST query `ts_d1 <= ts_h1 - 86_400` so every daily close is strictly >= 24h completed!
    """
    if macro_npz_path is None or not macro_npz_path.is_file():
        return {}
    z = np.load(macro_npz_path, allow_pickle=False)
    raw: dict[str, tuple[np.ndarray, np.ndarray]] = {}
    needed = ["VIX", "DXY", "TNX", "HYG", "TLT", "SPX", "NDX", "DAX", "N225", "GOLD", "OIL", "COPPER"]
    for sym in needed:
        if f"{sym}__ts" in z.files and f"{sym}__c" in z.files:
            ts = z[f"{sym}__ts"].astype(np.int64)
            c = np.maximum(z[f"{sym}__c"].astype(np.float64), 1e-6)
            order = np.argsort(ts)
            raw[sym] = (ts[order], c[order])

    table: dict[str, tuple[np.ndarray, np.ndarray]] = {}

    def _log_ret(c: np.ndarray, k: int) -> np.ndarray:
        r = np.zeros(len(c), dtype=np.float64)
        if len(c) > k:
            r[k:] = np.log(c[k:] / np.maximum(c[:-k], 1e-6))
        return r

    if "VIX" in raw:
        ts, c = raw["VIX"]
        mu60 = _rolling_mean_causal(c, 60)
        sd60 = _rolling_std_causal(c, 60)
        table["vix_z"] = (ts, np.clip((c - mu60) / np.maximum(sd60, 1.0), -4.0, 4.0))
        table["vix_r5"] = (ts, np.clip(_log_ret(c, 5) / 0.15, -4.0, 4.0))
    if "DXY" in raw:
        ts, c = raw["DXY"]
        table["dxy_r5"] = (ts, np.clip(_log_ret(c, 5) / 0.012, -4.0, 4.0))
    if "TNX" in raw:
        ts, c = raw["TNX"]
        table["tnx_r10"] = (ts, np.clip(_log_ret(c, 10) / 0.05, -4.0, 4.0))
    if "SPX" in raw:
        ts, c = raw["SPX"]
        table["spx_r10"] = (ts, np.clip(_log_ret(c, 10) / 0.03, -4.0, 4.0))
    if "HYG" in raw and "TLT" in raw:
        ts_h, ch = raw["HYG"]; ts_t, ct = raw["TLT"]
        rh = _log_ret(ch, 10); rt = _log_ret(ct, 10)
        idx_t = np.searchsorted(ts_t, ts_h, side="right") - 1
        rt_al = np.where(idx_t >= 0, rt[np.maximum(idx_t, 0)], 0.0)
        table["hyg_tlt_r10"] = (ts_h, np.clip((rh - rt_al) / 0.025, -4.0, 4.0))
    if "GOLD" in raw and "OIL" in raw:
        ts_g, cg = raw["GOLD"]; ts_o, co = raw["OIL"]
        rg = _log_ret(cg, 10); ro = _log_ret(co, 10)
        idx_o = np.searchsorted(ts_o, ts_g, side="right") - 1
        ro_al = np.where(idx_o >= 0, ro[np.maximum(idx_o, 0)], 0.0)
        table["gold_oil_r10"] = (ts_g, np.clip((rg - ro_al) / 0.06, -4.0, 4.0))

    # Cross-asset global macro dispersion anchored on SPX calendar
    if "SPX" in raw:
        ts_ref = raw["SPX"][0]
        rets = []
        for s in ["SPX", "NDX", "DAX", "N225", "GOLD", "OIL", "COPPER", "DXY", "TLT"]:
            if s not in raw:
                continue
            ts_s, cs = raw[s]
            rs = _log_ret(cs, 10)
            sd = np.maximum(_rolling_std_causal(rs, 60), 1e-4)
            z_s = np.clip(rs / sd, -4.0, 4.0)
            idx = np.searchsorted(ts_s, ts_ref, side="right") - 1
            rets.append(np.where(idx >= 0, z_s[np.maximum(idx, 0)], 0.0))
        if len(rets) >= 3:
            mat = np.vstack(rets)
            disp = np.std(mat, axis=0)
            table["macro_disp"] = (ts_ref, np.clip((disp - 0.9) / 0.5, -3.0, 4.0))
    return table


def align_macro_8_strictly_causal(h1_ts: np.ndarray, macro_table: dict[str, tuple[np.ndarray, np.ndarray]]) -> np.ndarray:
    """Strictly causal alignment: uses ONLY daily bars with `ts_d1 <= h1_ts - 86_400` (at least 24h completed!)."""
    n = len(h1_ts)
    out = np.zeros((n, 8), dtype=np.float64)
    if not macro_table:
        return out
    cutoff = h1_ts.astype(np.int64) - 86_400
    keys = ["vix_z", "vix_r5", "dxy_r5", "tnx_r10", "hyg_tlt_r10", "spx_r10", "gold_oil_r10", "macro_disp"]
    for col, k in enumerate(keys):
        if k not in macro_table:
            continue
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
    sym: str,
    ts: np.ndarray,
    o: np.ndarray,
    h: np.ndarray,
    l: np.ndarray,
    c: np.ndarray,
    v: np.ndarray,
    spr: np.ndarray,
    cvd: np.ndarray,
    m15_dict: dict[str, np.ndarray] | None,
    macro_table: dict[str, tuple[np.ndarray, np.ndarray]],
) -> dict[str, np.ndarray] | None:
    n = len(c)
    if n < 500:
        return None
    ts = ts.astype(np.int64)
    o = o.astype(np.float64); h = h.astype(np.float64)
    l = l.astype(np.float64); c = c.astype(np.float64)
    v = np.maximum(v.astype(np.float64), 1.0)
    spr = np.maximum(spr.astype(np.float64), 0.0)
    cvd = cvd.astype(np.float64)

    atr14 = _rolling_atr(h, l, c, 14)
    atr6 = _rolling_atr(h, l, c, 6)
    atr48 = _rolling_atr(h, l, c, 48)
    ema12 = _ema_causal(c, 12); ema26 = _ema_causal(c, 26); ema50 = _ema_causal(c, 50)

    def _ret(k: int) -> np.ndarray:
        r = np.zeros(n, dtype=np.float64)
        r[k:] = (c[k:] - c[:-k]) / (atr14[k:] * math.sqrt(k))
        return np.clip(r, -5.0, 5.0)

    r1, r3, r4, r6, r12, r24 = _ret(1), _ret(3), _ret(4), _ret(6), _ret(12), _ret(24)
    ema_d = np.clip((c - ema26) / (2.5 * atr14), -5.0, 5.0)
    ema_sl = np.clip((ema12 - ema50) / (3.0 * atr14), -5.0, 5.0)
    dc = np.concatenate(([0.0], np.diff(c)))
    abs_dc = np.abs(dc)
    path10 = np.maximum(_rolling_mean_causal(abs_dc, 10) * 10.0, 1e-9)
    c10 = np.concatenate((np.full(10, c[0]), c[:-10]))
    teff = np.clip((c - c10) / path10, -1.0, 1.0)
    up_e = _ema_causal(np.maximum(dc, 0.0), 14)
    dn_e = _ema_causal(np.maximum(-dc, 0.0), 14)
    rsi = np.clip(2.0 * (up_e / np.maximum(up_e + dn_e, 1e-9)) - 1.0, -1.0, 1.0)
    rng = np.maximum(h - l, 1e-9)
    clv = np.clip((2.0 * c - h - l) / rng, -1.0, 1.0)
    uw = h - np.maximum(o, c); lw = np.minimum(o, c) - l
    wick = np.clip(_ema_causal((lw - uw) / atr14, 4), -3.0, 3.0)
    lv = np.log1p(v)
    vol_z = np.clip(lv - _ema_causal(lv, 24), -4.0, 4.0)
    ofi = np.clip(clv * np.exp(np.clip(vol_z, -1.5, 1.5)), -3.0, 3.0)
    atr_sqz = np.clip(np.log(atr6 / np.maximum(atr48, 1e-9)), -2.5, 2.5)
    r4a = np.concatenate((np.zeros(4), np.abs(c[4:] - c[:-4])))
    hurst_vr = np.clip(np.log(np.maximum(_ema_causal(r4a, 24), 1e-9) / np.maximum(2.0 * _ema_causal(abs_dc, 24), 1e-9)), -2.0, 2.0)
    rng_atr = np.clip(rng / atr14 - 1.0, -2.0, 5.0)
    spr_atr = np.clip(spr / atr14, 0.0, 1.5)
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

    # Strictly causal static trade outcomes + MFE/MAE (entry at NEXT bar open `o[i+1]`)
    risk = np.maximum(SL_MULT * atr14, 1e-9)
    spr_base = _ema_causal(spr, 96)
    spr_spike_full = np.clip(spr / np.maximum(spr_base, 1e-9), 0.0, 10.0).astype(np.float32)

    start = 200
    end = n - HORIZON_BARS - 2
    if end <= start + 100:
        return None
    m = end - start
    lr1 = np.empty(m, dtype=np.float32); lr2 = np.empty(m, dtype=np.float32)
    sr1 = np.empty(m, dtype=np.float32); sr2 = np.empty(m, dtype=np.float32)
    lmfe = np.empty(m, dtype=np.float32); lmae = np.empty(m, dtype=np.float32)
    smfe = np.empty(m, dtype=np.float32); smae = np.empty(m, dtype=np.float32)
    ts_exit = np.empty(m, dtype=np.int64)
    spr2x_r = np.empty(m, dtype=np.float32)

    for k in range(m):
        i = start + k
        rk = risk[i]
        ent = o[i + 1]
        sp_ent = spr[i + 1]
        spr2x_r[k] = min(2.0 * spr[i] / rk, 5.0)
        l_sl = ent - rk; l_tp = ent + (TP_MULT / SL_MULT) * rk
        s_sl = ent + rk; s_tp = ent - (TP_MULT / SL_MULT) * rk
        l_done = False; s_done = False
        l_g = 0.0; l_c1 = 0.0; l_ex = i + HORIZON_BARS
        s_g = 0.0; s_c1 = 0.0; s_ex = i + HORIZON_BARS
        l_max_r = 0.0; l_min_r = 0.0
        s_max_r = 0.0; s_min_r = 0.0

        for j in range(i + 1, i + HORIZON_BARS + 1):
            hi = h[j]; lo = l[j]; op = o[j]; sp_j = spr[j]
            fav_l = (hi - ent) / rk; adv_l = (ent - lo) / rk
            if fav_l > l_max_r: l_max_r = fav_l
            if adv_l > l_min_r: l_min_r = adv_l
            fav_s = (ent - lo) / rk; adv_s = (hi - ent) / rk
            if fav_s > s_max_r: s_max_r = fav_s
            if adv_s > s_min_r: s_min_r = adv_s

            if not l_done:
                if j > i + 1 and op <= l_sl:
                    l_g = (op - ent) / rk; l_c1 = 0.5 * (sp_ent + sp_j) / rk; l_ex = j; l_done = True
                elif lo <= l_sl:
                    l_g = -1.0; l_c1 = 0.5 * (sp_ent + sp_j) / rk; l_ex = j; l_done = True
                elif j > i + 1 and op >= l_tp:
                    l_g = (op - ent) / rk; l_c1 = 0.5 * (sp_ent + sp_j) / rk; l_ex = j; l_done = True
                elif hi >= l_tp:
                    l_g = TP_MULT / SL_MULT; l_c1 = 0.5 * (sp_ent + sp_j) / rk; l_ex = j; l_done = True
            if not s_done:
                if j > i + 1 and op >= s_sl:
                    s_g = (ent - op) / rk; s_c1 = 0.5 * (sp_ent + sp_j) / rk; s_ex = j; s_done = True
                elif hi >= s_sl:
                    s_g = -1.0; s_c1 = 0.5 * (sp_ent + sp_j) / rk; s_ex = j; s_done = True
                elif j > i + 1 and op <= s_tp:
                    s_g = (ent - op) / rk; s_c1 = 0.5 * (sp_ent + sp_j) / rk; s_ex = j; s_done = True
                elif lo <= s_tp:
                    s_g = TP_MULT / SL_MULT; s_c1 = 0.5 * (sp_ent + sp_j) / rk; s_ex = j; s_done = True
            if l_done and s_done:
                break
        if not l_done:
            j = i + HORIZON_BARS
            l_g = (c[j] - ent) / rk; l_c1 = 0.5 * (sp_ent + spr[j]) / rk; l_ex = j
        if not s_done:
            j = i + HORIZON_BARS
            s_g = (ent - c[j]) / rk; s_c1 = 0.5 * (sp_ent + spr[j]) / rk; s_ex = j
        lr1[k] = l_g - l_c1; lr2[k] = l_g - 2.0 * l_c1
        sr1[k] = s_g - s_c1; sr2[k] = s_g - 2.0 * s_c1
        lmfe[k] = min(l_max_r, 4.0); lmae[k] = min(l_min_r, 3.0)
        smfe[k] = min(s_max_r, 4.0); smae[k] = min(s_min_r, 3.0)
        ts_exit[k] = ts[max(l_ex, s_ex)]

    spr2x_full_causal = np.minimum(2.0 * spr / risk, 5.0)
    spr2x_ema240 = _ema_causal(spr2x_full_causal, 240)
    ctx_6 = asset_class_context_6(sym, spr2x_ema240)

    return {
        "sym": sym,
        "start": start,
        "end": end,
        "ts_full": ts,
        "o_full": o.astype(np.float32),
        "h_full": h.astype(np.float32),
        "l_full": l.astype(np.float32),
        "c_full": c.astype(np.float32),
        "spr_full": spr.astype(np.float32),
        "atr14_full": atr14.astype(np.float32),
        "X48_full": X48_full.astype(np.float32),
        "macro8_full": macro_8.astype(np.float32),
        "ctx6_full": ctx_6.astype(np.float32),
        "m15_late_full": m15_f[:, 0].astype(np.float32),
        "h4_emad_full": h4[:, 3].astype(np.float32),
        "r1_full": r1, "r4_full": r4, "atr_sqz_full": atr_sqz, "ema_d_full": ema_d,
        "seq8_full": np.column_stack([r1, r4, clv, wick, ofi, vol_z, atr_sqz, spr_atr]).astype(np.float32),
        "ts": ts[start:end],
        "ts_exit": ts_exit,
        "lr1": lr1, "lr2": lr2, "sr1": sr1, "sr2": sr2,
        "lmfe": lmfe, "lmae": lmae, "smfe": smfe, "smae": smae,
        "spr2x_r": spr2x_r,
        "spr_spike": spr_spike_full[start:end],
    }


def enrich_cross_asset_synchronous(panels: dict[str, dict[str, np.ndarray]]) -> None:
    """Strictly causal Cross-Asset Lead-Lag + Depth-2 Lévy + 72f + 48x12 Multi-Scale Sequence."""
    ts_sum: dict[int, float] = {}
    ts_cnt: dict[int, int] = {}
    for d in panels.values():
        ts_a = d["ts_full"]; ed = d["ema_d_full"]
        for t_val, e_val in zip(ts_a, ed):
            ti = int(t_val)
            ts_sum[ti] = ts_sum.get(ti, 0.0) + (1.0 if e_val > 0.0 else -1.0)
            ts_cnt[ti] = ts_cnt.get(ti, 0) + 1

    for sym, d in panels.items():
        ts_s = d["ts_full"]
        n = len(ts_s)
        p1_sym, s1, p2_sym, s2 = PEER_MAP.get(sym, ("SPX500", 1.0, "EURUSD", 1.0))

        def _align_peer(psym: str, sign_c: float) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
            if psym not in panels or psym == sym:
                z = np.zeros(n, dtype=np.float64)
                return z, z, z
            pd = panels[psym]
            pts = pd["ts_full"]
            idx = np.searchsorted(pts, ts_s, side="right") - 1
            ok = (idx >= 0) & ((ts_s - pts[np.maximum(idx, 0)]) <= 4 * 3600)
            idx_c = np.maximum(idx, 0)
            pr1 = np.where(ok, sign_c * pd["r1_full"][idx_c], 0.0)
            pr4 = np.where(ok, sign_c * pd["r4_full"][idx_c], 0.0)
            pvr = np.where(ok, pd["atr_sqz_full"][idx_c], 0.0)
            return pr1, pr4, pvr

        p1_r1, p1_r4, p1_vr = _align_peer(p1_sym, s1)
        p2_r1, p2_r4, _ = _align_peer(p2_sym, s2)
        sym_r1 = d["r1_full"]; sym_r4 = d["r4_full"]
        rel_p1 = np.clip(sym_r4 - p1_r4, -5.0, 5.0)
        rel_p2 = np.clip(sym_r4 - p2_r4, -5.0, 5.0)

        levy_mag_p1 = levy_area_rolling(p1_r1, sym_r1, w=8)
        levy_mag_p2 = levy_area_rolling(p2_r1, sym_r1, w=8)
        levy_dir_p1 = np.clip(levy_mag_p1 * np.tanh(p1_r4), -4.0, 4.0)
        levy_dir_p2 = np.clip(levy_mag_p2 * np.tanh(p2_r4), -4.0, 4.0)

        ed_self = d["ema_d_full"]
        breadth = np.zeros(n, dtype=np.float64)
        for i in range(n):
            ti = int(ts_s[i])
            c_tot = ts_cnt.get(ti, 1) - 1
            if c_tot >= 2:
                s_other = ts_sum[ti] - (1.0 if ed_self[i] > 0.0 else -1.0)
                breadth[i] = s_other / c_tot

        cross_10 = np.column_stack([
            p1_r1, p1_r4, p2_r4, rel_p1, rel_p2,
            levy_dir_p1, levy_dir_p2, breadth, levy_mag_p1, p1_vr,
        ]).astype(np.float32)

        X72_full = np.nan_to_num(
            np.concatenate([d["X48_full"], cross_10, d["macro8_full"], d["ctx6_full"]], axis=1),
            nan=0.0, posinf=0.0, neginf=0.0,
        ).astype(np.float32)

        seq12_full = np.nan_to_num(
            np.column_stack([
                d["seq8_full"],
                d["m15_late_full"],
                p1_r1.astype(np.float32),
                p2_r1.astype(np.float32),
                d["h4_emad_full"],
            ]),
            nan=0.0, posinf=0.0, neginf=0.0,
        ).astype(np.float32)

        st, en = d["start"], d["end"]
        d["X_full"] = X72_full
        d["X"] = X72_full[st:en]
        # Store compact full sequence array + start offset (zero memory blowup for 48x12!)
        d["seq12_full"] = seq12_full

    for d in panels.values():
        del d["X48_full"], d["macro8_full"], d["ctx6_full"], d["seq8_full"]
        del d["m15_late_full"], d["h4_emad_full"], d["r1_full"], d["r4_full"], d["atr_sqz_full"], d["ema_d_full"]


def run_causality_gate() -> None:
    """Verify 0.00e+00 causality across all 72 features (including daily macro & cross-asset) and 48x12 sequence!"""
    rng = np.random.default_rng(909)
    n = 600
    ts = np.arange(n, dtype=np.int64) * 3600 + 1_700_000_000
    c = 100.0 + np.cumsum(rng.normal(0, 0.35, n))
    o = np.concatenate(([c[0]], c[:-1]))
    h = np.maximum(o, c) + np.abs(rng.normal(0, 0.25, n))
    l = np.minimum(o, c) - np.abs(rng.normal(0, 0.25, n))
    v = np.exp(rng.normal(5.0, 0.5, n))
    spr = np.full(n, 0.02)
    cvd = rng.normal(0, 15.0, n)

    # Synthetic daily macro series
    d_ts = np.arange(60, dtype=np.int64) * 86_400 + 1_697_000_000
    d_v = rng.normal(0.0, 1.0, 60)
    mt1 = {"vix_z": (d_ts.copy(), d_v.copy()), "dxy_r5": (d_ts.copy(), d_v.copy())}
    mt2 = {"vix_z": (d_ts.copy(), d_v.copy()), "dxy_r5": (d_ts.copy(), d_v.copy())}

    cut = 340
    cut_ts = int(ts[cut])
    # Corrupt ALL macro bars strictly after `cut_ts - 86_400` and ALL H1 bars strictly after `cut`!
    mt2["vix_z"][1][d_ts > cut_ts - 86_400] += 99.0
    mt2["dxy_r5"][1][d_ts > cut_ts - 86_400] -= 99.0

    c2 = c.copy(); h2 = h.copy(); l2 = l.copy(); o2 = o.copy()
    c2[cut + 1 :] *= 5.0; h2[cut + 1 :] *= 5.0; l2[cut + 1 :] *= 5.0; o2[cut + 1 :] *= 5.0

    p1 = {
        "EURUSD": build_symbol_base_panel("EURUSD", ts, o, h, l, c, v, spr, cvd, None, mt1),
        "GBPUSD": build_symbol_base_panel("GBPUSD", ts, o, h, l, c * 1.1, v, spr, cvd, None, mt1),
    }
    p2 = {
        "EURUSD": build_symbol_base_panel("EURUSD", ts, o2, h2, l2, c2, v, spr, cvd, None, mt2),
        "GBPUSD": build_symbol_base_panel("GBPUSD", ts, o2, h2, l2, c2 * 1.1, v, spr, cvd, None, mt2),
    }
    enrich_cross_asset_synchronous(p1)
    enrich_cross_asset_synchronous(p2)

    rel_cut = cut - p1["EURUSD"]["start"]
    dx = float(np.max(np.abs(p1["EURUSD"]["X"][: rel_cut + 1] - p2["EURUSD"]["X"][: rel_cut + 1])))
    ds = float(np.max(np.abs(p1["EURUSD"]["seq12_full"][: cut + 1] - p2["EURUSD"]["seq12_full"][: cut + 1])))
    assert dx == 0.0 and ds == 0.0, f"WAVE 9 CAUSALITY BREACH: dx={dx}, ds={ds}"
    print(f"  [WAVE 9 CAUSALITY GATE PASS] 72f + 48x12seq + Macro: max_diff_X={dx:.2e}, max_diff_SEQ={ds:.2e}", flush=True)


# ------------------------------------------------------------------ 2. Wave 9 Frontier Models (~8.8M Teacher + ~1.05M EdgePro Student)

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


class SparseSwiGLUMoE(nn.Module):
    """DeepSeek-style Shared + Top-2 Sparse Routed SwiGLU Mixture-of-Experts with Switch load-balance loss."""
    def __init__(self, dim: int, hidden_dim: int, n_experts: int = 4, top_k: int = 2, dropout: float = 0.10) -> None:
        super().__init__()
        self.n_experts = n_experts
        self.top_k = top_k
        self.shared = SwiGLU(dim, hidden_dim, dropout=dropout)
        self.router = nn.Linear(dim, n_experts, bias=False)
        self.experts = nn.ModuleList([SwiGLU(dim, hidden_dim, dropout=dropout) for _ in range(n_experts)])

    def forward(self, x: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
        # x: (B, T, D)
        logits = self.router(x)
        probs = F.softmax(logits, dim=-1)
        top_w, top_i = torch.topk(probs, k=self.top_k, dim=-1)
        top_w = top_w / (top_w.sum(dim=-1, keepdim=True) + 1e-6)

        # Compute all experts cleanly (vectorized for n_experts=4 -> super fast on T4 Tensor Cores!)
        all_out = torch.stack([exp(x) for exp in self.experts], dim=-2)  # (B, T, E, D)
        mask = torch.zeros_like(probs)
        mask.scatter_(-1, top_i, top_w)
        routed = (all_out * mask.unsqueeze(-1)).sum(dim=-2)

        # Switch-Transformer load balancing auxiliary loss
        f_i = (mask > 0).float().mean(dim=(0, 1))
        p_i = probs.mean(dim=(0, 1))
        aux_loss = self.n_experts * (f_i * p_i).sum()
        return 0.5 * self.shared(x) + 0.5 * routed, aux_loss


def _apply_rope(q: torch.Tensor, k: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
    # q, k: (B, H, T, Dh)
    T, Dh = q.shape[2], q.shape[3]
    half = Dh // 2
    inv_freq = 1.0 / (10000.0 ** (torch.arange(0, half, device=q.device, dtype=q.dtype) / half))
    pos = torch.arange(T, device=q.device, dtype=q.dtype)
    freqs = torch.outer(pos, inv_freq)
    cos = freqs.cos()[None, None, :, :]
    sin = freqs.sin()[None, None, :, :]
    q1, q2 = q[..., :half], q[..., half:]
    k1, k2 = k[..., :half], k[..., half:]
    q_rot = torch.cat([q1 * cos - q2 * sin, q1 * sin + q2 * cos], dim=-1)
    k_rot = torch.cat([k1 * cos - k2 * sin, k1 * sin + k2 * cos], dim=-1)
    return q_rot, k_rot


class CausalRoPEMoEBlock(nn.Module):
    def __init__(self, d_model: int = 384, n_heads: int = 6, d_ff: int = 448, n_experts: int = 4, dropout: float = 0.12) -> None:
        super().__init__()
        self.n_heads = n_heads
        self.d_head = d_model // n_heads
        self.norm1 = RMSNorm(d_model)
        self.qkv = nn.Linear(d_model, d_model * 3, bias=False)
        self.proj = nn.Linear(d_model, d_model, bias=False)
        self.drop = nn.Dropout(dropout)
        self.norm2 = RMSNorm(d_model)
        self.moe = SparseSwiGLUMoE(d_model, d_ff, n_experts=n_experts, top_k=2, dropout=dropout)

    def forward(self, x: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
        B, T, D = x.shape
        h = self.norm1(x)
        qkv = self.qkv(h).view(B, T, 3, self.n_heads, self.d_head)
        q, k, v = qkv.unbind(dim=2)
        q = q.transpose(1, 2); k = k.transpose(1, 2); v = v.transpose(1, 2)
        q, k = _apply_rope(q, k)
        attn = F.scaled_dot_product_attention(q, k, v, is_causal=True, dropout_p=self.drop.p if self.training else 0.0)
        x = x + self.drop(self.proj(attn.transpose(1, 2).contiguous().view(B, T, D)))
        moe_out, aux = self.moe(self.norm2(x))
        x = x + self.drop(moe_out)
        return x, aux


class PeriodicEmbeddings(nn.Module):
    def __init__(self, in_dim: int, n_freq: int = 8, out_dim: int = 384, sigma: float = 0.35) -> None:
        super().__init__()
        self.freq = nn.Parameter(torch.randn(in_dim, n_freq) * sigma)
        self.proj = nn.Linear(in_dim * (2 * n_freq + 1), out_dim)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        ang = 2.0 * math.pi * x.unsqueeze(-1) * self.freq.unsqueeze(0)
        feat = torch.cat([x, torch.sin(ang).flatten(1), torch.cos(ang).flatten(1)], dim=1)
        return F.silu(self.proj(feat))


class NexusV11MacroMoETransformer(nn.Module):
    """~8.8M-Parameter Frontier Trading Architecture:
    Dual-Scale Causal Patch Tokenizer (48x12 -> 12 tokens) + 4-Layer RoPE Causal Transformer w/ SwiGLU MoE
    + Regime-to-Sequence Cross-Attention + Deep Adaptive Dory K=6 SwiGLU Refinement
    + Distributional QR-DQN 5-Quantile Critic + MFE/MAE Heads + Exact BUY<->SELL Sign-Equivariance!
    """
    def __init__(
        self,
        feat_dim: int = FEAT_DIM,
        seq_ch: int = SEQ_CH,
        d_model: int = 384,
        n_layers: int = 4,
        n_heads: int = 6,
        d_ff_moe: int = 448,
        n_experts: int = 4,
        n_loops: int = 6,
        dropout: float = 0.15,
    ) -> None:
        super().__init__()
        self.d_model = d_model
        self.n_loops = n_loops
        # Dual-scale causal patch tokenizer: 48 bars -> 12 tokens (stride 4)
        self.patch_fine = nn.Conv1d(seq_ch, d_model, kernel_size=4, stride=4)
        self.patch_swing = nn.Conv1d(seq_ch, d_model, kernel_size=12, stride=4)
        self.patch_fuse = nn.Linear(d_model * 2, d_model)
        self.patch_norm = RMSNorm(d_model)

        self.blocks = nn.ModuleList([
            CausalRoPEMoEBlock(d_model=d_model, n_heads=n_heads, d_ff=d_ff_moe, n_experts=n_experts, dropout=dropout)
            for _ in range(n_layers)
        ])
        self.seq_norm = RMSNorm(d_model)

        # Regime Periodic Embeddings + Cross-Attention over the 12 multi-scale tokens
        self.plr = PeriodicEmbeddings(feat_dim, n_freq=8, out_dim=d_model)
        self.cross_q = nn.Linear(d_model, d_model, bias=False)
        self.cross_kv = nn.Linear(d_model, d_model * 2, bias=False)
        self.cross_out = nn.Linear(d_model, d_model, bias=False)
        self.fuse = nn.Linear(d_model * 3, d_model)
        self.drop = nn.Dropout(dropout)

        # Deep Adaptive Dory K=6 SwiGLU Latent Refinement Loop
        self.loop_norm = RMSNorm(d_model)
        self.loop_swiglu = SwiGLU(d_model * 2, d_model * 2, dropout=dropout)
        self.loop_proj = nn.Linear(d_model * 2, d_model, bias=False)
        self.loop_gate = nn.Linear(d_model * 2, d_model)

        # Distributional QR-DQN + MFE/MAE + Classification Heads
        self.head_cls = nn.Linear(d_model, 3)
        self.head_quant = nn.Linear(d_model, 2 * N_QUANTILES)   # [buy_q5, sell_q5]
        self.head_mfe_mae = nn.Linear(d_model, 4)               # [lmfe, lmae, smfe, smae]

        self.register_buffer("sign_mask", torch.from_numpy(SIGN_MASK_72))
        self.register_buffer("seq_sign", torch.from_numpy(SEQ_SIGN_12))

    def _run_one(self, x: torch.Tensor, seq: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor]:
        # seq: (B, 48, 12) -> (B, 12, 48)
        st = seq.transpose(1, 2)
        pf = self.patch_fine(st)                                # (B, D, 12)
        ps = self.patch_swing(F.pad(st, (8, 0)))                # strictly causal left-pad! (B, D, 12)
        tok = self.patch_norm(F.silu(self.patch_fuse(torch.cat([pf, ps], dim=1).transpose(1, 2))))

        aux_tot = x.new_zeros(())
        for blk in self.blocks:
            tok, aux = blk(tok)
            aux_tot = aux_tot + aux
        tok = self.seq_norm(tok)                                # (B, 12, D)

        reg = self.plr(x)                                       # (B, D)
        # Single-query multi-head cross-attention from regime query into 12 causal tokens
        B, T, D = tok.shape
        H = 6; dh = D // H
        q = self.cross_q(reg).view(B, H, 1, dh)
        kv = self.cross_kv(tok).view(B, T, 2, H, dh)
        k, v = kv.unbind(dim=2)
        k = k.transpose(1, 2); v = v.transpose(1, 2)
        ctx = F.scaled_dot_product_attention(q, k, v).transpose(1, 2).contiguous().view(B, D)
        ctx = self.cross_out(ctx)

        h0 = F.silu(self.fuse(torch.cat([reg, ctx, tok[:, -1, :]], dim=1)))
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
        l_fin = self.head_cls(hf)
        q_fin = self.head_quant(hf).view(B, 2, N_QUANTILES)
        mm_fin = F.softplus(self.head_mfe_mae(hf))
        return l_fin, q_fin, mm_fin, l_mid, q_mid, aux_tot / len(self.blocks)

    def forward(self, x: torch.Tensor, seq: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor]:
        lf_p, qf_p, mm_p, lm_p, qm_p, aux_p = self._run_one(x, seq)
        lf_n, qf_n, mm_n, lm_n, qm_n, aux_n = self._run_one(x * self.sign_mask, seq * self.seq_sign)
        l_fin = 0.5 * (lf_p + lf_n[:, [1, 0, 2]])
        q_fin = 0.5 * (qf_p + qf_n[:, [1, 0], :])
        mm_fin = 0.5 * (mm_p + mm_n[:, [2, 3, 0, 1]])
        l_mid = 0.5 * (lm_p + lm_n[:, [1, 0, 2]])
        q_mid = 0.5 * (qm_p + qm_n[:, [1, 0], :])
        return l_fin, q_fin, mm_fin, l_mid, q_mid, 0.5 * (aux_p + aux_n)


class NexusV11EdgeProStudent(nn.Module):
    """~1.05M-Param Pure-Rust EdgePro Student (10.7x bigger than Wave 8c 97K Student!):
    `72 -> PeriodicEmbeddings(6) -> 256 -> K=6 Deep SwiGLU Dory Loop -> [logits_3, Q_2x_2, CVaR_25_2, MFE_2] + Skip`.
    Exact BUY<->SELL sign-equivariant (`sym_err=0.0`), zero external dependencies in pure Rust (~4.1 MB, <90 us/bar)!
    """
    def __init__(self, feat_dim: int = FEAT_DIM, n_freq: int = 6, d_model: int = 256, n_loops: int = 6) -> None:
        super().__init__()
        self.feat_dim = feat_dim
        self.n_freq = n_freq
        self.d_model = d_model
        self.n_loops = n_loops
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
        lc = self.head_cls(hf) + self.skip_cls(x)
        qc = self.head_q(hf) + self.skip_q(x)
        cv = self.head_cvar(hf)
        mf = F.softplus(self.head_mfe(hf))
        return lc, qc, cv, mf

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
    """Weighted QR-DQN Pinball Quantile Loss over (B, 2, 5) vs (B, 2)."""
    taus = pred_q.new_tensor(QUANTILE_TAUS).view(1, 1, N_QUANTILES)
    diff = target.unsqueeze(-1) - pred_q
    loss = torch.maximum(taus * diff, (taus - 1.0) * diff).mean(dim=(1, 2))
    return (loss * sample_w).mean()


# ------------------------------------------------------------------ 3. Strictly Causal Learner-1 Memory Graph + DoryExitCritic v3

@dataclasses.dataclass
class LearnerEpisode:
    symbol: str
    session_bucket: int
    vol_bucket: int
    side: int
    realized_r: float
    slippage_r: float
    exit_ts: int
    fingerprint: np.ndarray


@dataclasses.dataclass
class RegimeNode:
    symbol: str
    session_bucket: int
    vol_bucket: int
    centroid: np.ndarray
    long_mean_r: float = 0.0
    short_mean_r: float = 0.0
    long_weight: float = 0.0
    short_weight: float = 0.0
    mean_slippage_r: float = 0.0
    contradiction_score: float = 0.0
    last_updated_ts: int = 0
    total_episodes: int = 0


class LearnerMemoryGraph:
    def __init__(self) -> None:
        self.half_life_sec = 45.0 * 86_400.0
        self.max_episodes = 8_000
        self.max_nodes = 192
        self.min_eff_weight = 4.0
        self.ema_alpha = 0.14
        self.contradiction_fast_alpha = 0.35
        self.episodes: list[LearnerEpisode] = []
        self.nodes: dict[tuple[str, int, int], RegimeNode] = {}

    def ingest_settled_trade(self, ep: LearnerEpisode, now_ts: int) -> bool:
        if ep.exit_ts > now_ts:
            return False
        self.episodes.append(ep)
        if len(self.episodes) > self.max_episodes:
            self.episodes = self.episodes[-self.max_episodes :]
        return True

    def dream(self, now_ts: int) -> None:
        if not self.episodes:
            return
        ln2 = math.log(2.0)
        new_nodes: dict[tuple[str, int, int], RegimeNode] = {}
        for ep in self.episodes:
            if ep.exit_ts > now_ts:
                continue
            age = max(0.0, float(now_ts - ep.exit_ts))
            ep_w = math.exp(-ln2 * age / self.half_life_sec)
            if ep_w < 0.05:
                continue
            key = (ep.symbol, ep.session_bucket, ep.vol_bucket)
            if key in new_nodes:
                n = new_nodes[key]
                a = self.ema_alpha
                pm = n.long_mean_r if ep.side > 0 else n.short_mean_r
                pw = n.long_weight if ep.side > 0 else n.short_weight
                if pw >= 2.0 and abs(pm) >= 0.08 and (pm * ep.realized_r) < -0.02:
                    a = self.contradiction_fast_alpha
                    n.contradiction_score = min(10.0, n.contradiction_score + 1.0)
                    if ep.side > 0: n.long_weight *= 0.65
                    else: n.short_weight *= 0.65
                else:
                    n.contradiction_score *= 0.90
                if ep.side > 0:
                    nw = n.long_weight + ep_w
                    eff_a = max(a, ep_w / max(nw, 1e-6))
                    n.long_mean_r = (1.0 - eff_a) * n.long_mean_r + eff_a * ep.realized_r
                    n.long_weight = nw
                else:
                    nw = n.short_weight + ep_w
                    eff_a = max(a, ep_w / max(nw, 1e-6))
                    n.short_mean_r = (1.0 - eff_a) * n.short_mean_r + eff_a * ep.realized_r
                    n.short_weight = nw
                old_t = max(1e-6, n.long_weight + n.short_weight - ep_w)
                nt = old_t + ep_w
                n.mean_slippage_r = (n.mean_slippage_r * old_t + ep.slippage_r * ep_w) / nt
                mix = float(np.clip(ep_w / nt, 0.02, 0.5))
                n.centroid = (n.centroid * (1.0 - mix) + ep.fingerprint * mix).astype(np.float32)
                n.last_updated_ts = max(now_ts, n.last_updated_ts)
                n.total_episodes += 1
            else:
                new_nodes[key] = RegimeNode(
                    symbol=ep.symbol, session_bucket=ep.session_bucket, vol_bucket=ep.vol_bucket,
                    centroid=ep.fingerprint.copy(),
                    long_mean_r=ep.realized_r if ep.side > 0 else 0.0,
                    short_mean_r=ep.realized_r if ep.side < 0 else 0.0,
                    long_weight=ep_w if ep.side > 0 else 0.0,
                    short_weight=ep_w if ep.side < 0 else 0.0,
                    mean_slippage_r=ep.slippage_r, last_updated_ts=now_ts, total_episodes=1,
                )
        pruned = {k: v for k, v in new_nodes.items() if (v.long_weight + v.short_weight) >= 0.30}
        if len(pruned) > self.max_nodes:
            items = sorted(pruned.items(), key=lambda kv: kv[1].long_weight + kv[1].short_weight, reverse=True)
            pruned = dict(items[: self.max_nodes])
        self.nodes = pruned

    def retrieve_context(self, symbol: str, sess: int, vol_b: int, fp: np.ndarray, now_ts: int) -> tuple[float, float, float, float, bool]:
        if not self.nodes:
            return 0.0, 0.0, 0.0, 0.0, False
        ln2 = math.log(2.0)
        fp_n = float(np.linalg.norm(fp)) + 1e-6
        lw_s = sw_s = lm_s = sm_s = sl_s = tw_s = cs_s = 0.0
        for n in self.nodes.values():
            if n.symbol != symbol:
                continue
            age = max(0.0, float(now_ts - n.last_updated_ts))
            rec = math.exp(-ln2 * age / self.half_life_sec)
            sm = 1.0 if n.session_bucket == sess else 0.35
            vm = 1.0 if n.vol_bucket == vol_b else (0.55 if abs(n.vol_bucket - vol_b) == 1 else 0.25)
            cn = float(np.linalg.norm(n.centroid)) + 1e-6
            cos_s = max(0.0, float(np.dot(fp, n.centroid)) / (fp_n * cn))
            rel = rec * sm * vm * (0.45 + 0.55 * cos_s)
            if rel < 0.05:
                continue
            if n.long_weight > 0.0:
                w = rel * n.long_weight; lw_s += w; lm_s += w * n.long_mean_r
            if n.short_weight > 0.0:
                w = rel * n.short_weight; sw_s += w; sm_s += w * n.short_mean_r
            wt = rel * (n.long_weight + n.short_weight)
            tw_s += wt; sl_s += wt * n.mean_slippage_r; cs_s += wt * n.contradiction_score
        if tw_s <= 1e-6:
            return 0.0, 0.0, 0.0, 0.0, False
        le = float(np.clip(lm_s / lw_s, -1.5, 1.5)) if lw_s >= self.min_eff_weight else 0.0
        se = float(np.clip(sm_s / sw_s, -1.5, 1.5)) if sw_s >= self.min_eff_weight else 0.0
        slp = float(np.clip(sl_s / tw_s, 0.0, 1.0))
        trust = float(np.clip(tw_s / (tw_s + self.min_eff_weight), 0.0, 1.0))
        shift = (cs_s / tw_s) >= 2.2
        return le, se, slp, trust, shift


def dory_learner_veto_adjust(qb: float, qs: float, mem: tuple[float, float, float, float, bool]) -> tuple[float, float]:
    le, se, slp, trust, shift = mem
    if trust <= 1e-4 and not shift:
        return qb, qs
    pen_l = 0.25 * trust * min(0.0, le)
    pen_s = 0.25 * trust * min(0.0, se)
    slp_pen = 0.35 * trust * max(0.0, slp - 0.14)
    sh_pen = 0.08 if shift else 0.0
    return qb + pen_l - slp_pen - sh_pen, qs + pen_s - slp_pen - sh_pen


@dataclasses.dataclass
class ExitPolicyCfg:
    min_bars_before_exit: int = 3
    flip_prob: float = 0.56
    flip_gap: float = 0.18
    cut_val_thresh: float = -0.22
    profit_val_thresh: float = -0.30
    min_lock_r: float = 1.35
    be_trigger_r: float = 1.15
    partial_trigger_r: float = 0.0
    partial_close_frac: float = 0.0
    trail_start_r: float = 1.65
    trail_dist_r: float = 0.75
    runner_trigger_r: float = 1.70
    runner_prob: float = 0.38
    runner_tp_r: float = 3.50


def build_exit_state_12(
    unrealized_r: float, peak_r: float, bars_held: int, max_bars: int,
    p_same: float, p_opp: float, entry_prob: float,
    dir_r1: float, dir_r3: float, atr_sqz: float, spr_atr: float,
) -> np.ndarray:
    return np.array([
        np.clip(unrealized_r, -2.0, 5.0),
        np.clip(peak_r, 0.0, 6.0),
        np.clip(peak_r - unrealized_r, 0.0, 5.0),
        np.clip(bars_held / max(1.0, float(max_bars)), 0.0, 2.0),
        np.clip(p_same - p_opp, -1.0, 1.0),
        np.clip(p_opp, 0.0, 1.0),
        np.clip(p_same - entry_prob, -1.0, 1.0),
        np.clip(dir_r1, -5.0, 5.0),
        np.clip(dir_r3, -5.0, 5.0),
        np.clip(atr_sqz, -2.5, 2.5),
        np.clip(spr_atr, 0.0, 1.5),
        0.0,
    ], dtype=np.float64)


def train_exit_critic_v3(
    panels: dict[str, dict[str, np.ndarray]],
    probs_by_sym: dict[str, np.ndarray],
    ts_train_end: int,
    seed: int,
) -> dict[str, Any]:
    rng = np.random.default_rng(seed)
    xs, ys = [], []
    for sym, d in panels.items():
        if sym not in probs_by_sym:
            continue
        probs = probs_by_sym[sym]
        m = np.flatnonzero(d["ts_exit"] < ts_train_end)
        if len(m) < 200:
            continue
        sel = rng.choice(m, size=min(len(m), 3_000), replace=False)
        o, h, l, c, atr14, X = d["o_full"], d["h_full"], d["l_full"], d["c_full"], d["atr14_full"], d["X"]
        st0 = d["start"]
        for k in sel:
            p = probs[k]
            side = 1 if p[0] >= p[1] else -1
            if max(p[0], p[1]) < 0.36:
                continue
            i = st0 + int(k)
            rk = max(SL_MULT * float(atr14[i]), 1e-9)
            ent = float(o[i + 1])
            fin_r = float(d["lr2"][k] if side > 0 else d["sr2"][k])
            ep = float(p[0] if side > 0 else p[1])
            peak = 0.0
            for bh in range(1, HORIZON_BARS):
                j = i + bh
                ur = ((float(c[j]) - ent) / rk) if side > 0 else ((ent - float(c[j])) / rk)
                hi_r = ((float(h[j]) - ent) / rk) if side > 0 else ((ent - float(l[j])) / rk)
                lo_r = ((float(l[j]) - ent) / rk) if side > 0 else ((ent - float(h[j])) / rk)
                if hi_r > peak: peak = hi_r
                if lo_r <= -1.0 or hi_r >= TP_MULT / SL_MULT:
                    break
                if bh % 3 == 0 or ur < -0.35 or ur > 0.70:
                    kj = int(k) + bh
                    if kj >= len(probs):
                        break
                    pj = probs[kj]
                    ps = float(pj[0] if side > 0 else pj[1])
                    po = float(pj[1] if side > 0 else pj[0])
                    xj = X[kj]
                    xs.append(build_exit_state_12(
                        ur, peak, bh, HORIZON_BARS, ps, po, ep,
                        float(side * xj[0]), float(side * xj[1]), float(xj[13]), float(xj[16]),
                    ))
                    ys.append(np.clip(fin_r - ur, -2.5, 2.5))

    if len(xs) < 200:
        return {
            "hidden_dim": 32, "mean": np.zeros(EXIT_FEAT_DIM), "std": np.ones(EXIT_FEAT_DIM),
            "w1": np.zeros((32, EXIT_FEAT_DIM)), "b1": np.zeros(32),
            "w2": np.zeros(32), "b2": 0.0, "w_skip": np.zeros(EXIT_FEAT_DIM),
        }
    Xa = np.vstack(xs); ya = np.array(ys, dtype=np.float64)
    mu = Xa.mean(axis=0); sd = np.maximum(Xa.std(axis=0), 1e-3)
    Xn = np.clip((Xa - mu) / sd, -6.0, 6.0).astype(np.float32)

    torch.manual_seed(seed)
    hdim = 32
    w1 = nn.Parameter(torch.randn(hdim, EXIT_FEAT_DIM, device=DEVICE) * 0.15)
    b1 = nn.Parameter(torch.zeros(hdim, device=DEVICE))
    w2 = nn.Parameter(torch.randn(hdim, device=DEVICE) * 0.05)
    b2 = nn.Parameter(torch.zeros((), device=DEVICE))
    ws = nn.Parameter(torch.zeros(EXIT_FEAT_DIM, device=DEVICE))
    opt = torch.optim.AdamW([w1, b1, w2, b2, ws], lr=3e-3, weight_decay=2e-3)

    Xt = torch.from_numpy(Xn).to(DEVICE)
    yt = torch.from_numpy(ya.astype(np.float32)).to(DEVICE)
    for _ in range(18):
        perm = torch.randperm(len(Xt), device=DEVICE)
        for i in range(0, len(Xt), 2048):
            idx = perm[i : i + 2048]
            xb = Xt[idx]; yb = yt[idx]
            h = F.relu(xb @ w1.t() + b1)
            pred = (h * h) @ w2 + b2 + xb @ ws
            loss = F.smooth_l1_loss(pred, yb, beta=0.45)
            opt.zero_grad(); loss.backward(); opt.step()

    return {
        "hidden_dim": hdim, "mean": mu.astype(np.float64), "std": sd.astype(np.float64),
        "w1": w1.detach().cpu().numpy().astype(np.float64),
        "b1": b1.detach().cpu().numpy().astype(np.float64),
        "w2": w2.detach().cpu().numpy().astype(np.float64),
        "b2": float(b2.detach().cpu().item()),
        "w_skip": ws.detach().cpu().numpy().astype(np.float64),
    }


def predict_exit_net_np(net_dict: dict[str, Any], state12: np.ndarray) -> float:
    x = np.clip((state12 - net_dict["mean"]) / np.maximum(net_dict["std"], 1e-3), -6.0, 6.0)
    h = np.maximum(net_dict["w1"] @ x + net_dict["b1"], 0.0)
    out = float(net_dict["w2"] @ (h * h) + net_dict["b2"] + net_dict["w_skip"] @ x)
    return float(np.clip(out, -3.0, 3.0))


def simulate_trade_dynamic(
    d: dict[str, np.ndarray],
    bar_idx_rel: int,
    side: int,
    probs_all: np.ndarray,
    exit_net: dict[str, Any] | None,
    cfg: ExitPolicyCfg | None,
) -> tuple[float, float, int]:
    i = d["start"] + bar_idx_rel
    o, h, l, c, spr, atr14, ts_f = d["o_full"], d["h_full"], d["l_full"], d["c_full"], d["spr_full"], d["atr14_full"], d["ts_full"]
    risk = max(SL_MULT * float(atr14[i]), 1e-9)
    ent = float(o[i + 1])
    sp_ent = float(spr[i + 1])

    if cfg is None:
        r1 = float(d["lr1"][bar_idx_rel] if side > 0 else d["sr1"][bar_idx_rel])
        r2 = float(d["lr2"][bar_idx_rel] if side > 0 else d["sr2"][bar_idx_rel])
        return r1, r2, int(d["ts_exit"][bar_idx_rel])

    is_long = side > 0
    cur_sl = ent - risk if is_long else ent + risk
    cur_tp = ent + (TP_MULT / SL_MULT) * risk if is_long else ent - (TP_MULT / SL_MULT) * risk
    rem_frac = 1.0
    realized_gross = 0.0
    realized_cost1 = 0.0
    partial_taken = False
    peak_r = 0.0
    entry_prob = float(probs_all[bar_idx_rel, 0] if is_long else probs_all[bar_idx_rel, 1])
    n_rel = len(probs_all)

    for step_k, j in enumerate(range(i + 1, i + HORIZON_BARS + 1), start=1):
        if is_long:
            if step_k >= 2 and float(o[j]) <= cur_sl:
                px = float(o[j])
                realized_gross += rem_frac * (px - ent) / risk
                realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if float(l[j]) <= cur_sl:
                realized_gross += rem_frac * (cur_sl - ent) / risk
                realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if step_k >= 2 and float(o[j]) >= cur_tp:
                px = float(o[j])
                realized_gross += rem_frac * (px - ent) / risk
                realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if float(h[j]) >= cur_tp:
                realized_gross += rem_frac * (cur_tp - ent) / risk
                realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            hi_r = (float(h[j]) - ent) / risk
            cur_r = (float(c[j]) - ent) / risk
        else:
            if step_k >= 2 and float(o[j]) >= cur_sl:
                px = float(o[j])
                realized_gross += rem_frac * (ent - px) / risk
                realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if float(h[j]) >= cur_sl:
                realized_gross += rem_frac * (ent - cur_sl) / risk
                realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if step_k >= 2 and float(o[j]) <= cur_tp:
                px = float(o[j])
                realized_gross += rem_frac * (ent - px) / risk
                realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if float(l[j]) <= cur_tp:
                realized_gross += rem_frac * (ent - cur_tp) / risk
                realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            hi_r = (ent - float(l[j])) / risk
            cur_r = (ent - float(c[j])) / risk

        if hi_r > peak_r:
            peak_r = hi_r
        if step_k == HORIZON_BARS:
            realized_gross += rem_frac * cur_r
            realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
            return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])

        j_rel = bar_idx_rel + step_k
        if step_k < cfg.min_bars_before_exit or j_rel >= n_rel:
            continue
        pj = probs_all[j_rel]
        p_same = float(pj[0] if is_long else pj[1])
        p_opp = float(pj[1] if is_long else pj[0])
        xj = d["X"][j_rel]
        val_est = predict_exit_net_np(
            exit_net,
            build_exit_state_12(
                cur_r, peak_r, step_k, HORIZON_BARS, p_same, p_opp, entry_prob,
                float(side * xj[0]), float(side * xj[1]), float(xj[13]), float(xj[16]),
            ),
        ) if exit_net is not None else 0.0

        regime_flip = (p_opp >= cfg.flip_prob) and ((p_opp - p_same) >= cfg.flip_gap)
        if regime_flip or (cur_r < -0.15 and val_est <= cfg.cut_val_thresh):
            fill_px = float(o[j + 1])
            g_ex = ((fill_px - ent) / risk) if is_long else ((ent - fill_px) / risk)
            realized_gross += rem_frac * g_ex
            realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j + 1])) / risk
            return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j + 1])
        if cur_r >= cfg.min_lock_r and val_est <= cfg.profit_val_thresh:
            fill_px = float(o[j + 1])
            g_ex = ((fill_px - ent) / risk) if is_long else ((ent - fill_px) / risk)
            realized_gross += rem_frac * g_ex
            realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j + 1])) / risk
            return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j + 1])

        if (not partial_taken) and cfg.partial_trigger_r > 0.0 and cur_r >= cfg.partial_trigger_r:
            fill_px = float(o[j + 1])
            g_p = ((fill_px - ent) / risk) if is_long else ((ent - fill_px) / risk)
            frac = cfg.partial_close_frac
            realized_gross += frac * g_p
            realized_cost1 += frac * 0.5 * (sp_ent + float(spr[j + 1])) / risk
            rem_frac -= frac
            partial_taken = True
            be_px = ent + 0.05 * risk if is_long else ent - 0.05 * risk
            cur_sl = max(cur_sl, be_px) if is_long else min(cur_sl, be_px)

        if cur_r >= cfg.be_trigger_r:
            be_px = ent + 0.04 * risk if is_long else ent - 0.04 * risk
            cur_sl = max(cur_sl, be_px) if is_long else min(cur_sl, be_px)
        if peak_r >= cfg.trail_start_r:
            tr_r = max(0.25, peak_r - cfg.trail_dist_r)
            tr_px = ent + tr_r * risk if is_long else ent - tr_r * risk
            cur_sl = max(cur_sl, tr_px) if is_long else min(cur_sl, tr_px)
        if cur_r >= cfg.runner_trigger_r and p_same >= cfg.runner_prob and val_est > 0.0:
            run_tp = ent + cfg.runner_tp_r * risk if is_long else ent - cfg.runner_tp_r * risk
            cur_tp = max(cur_tp, run_tp) if is_long else min(cur_tp, run_tp)

    return 0.0, 0.0, int(ts_f[i + HORIZON_BARS])


# ------------------------------------------------------------------ 4. Honest Scoring & Open-Format Exporters

def score_trades(
    r1: np.ndarray, r2: np.ndarray, years: np.ndarray, ts_arr: np.ndarray,
    span_years: float, syms: list[str] | None = None, sessions: list[int] | None = None,
) -> dict[str, Any]:
    n = len(r2)
    if n == 0:
        return {
            "trades": 0, "trades_per_year": 0.0, "trade_tier": "Insufficient",
            "win_rate_2x_pct": 0.0, "net_r_1x": 0.0, "net_r_2x": 0.0,
            "avg_r_per_trade_1x": 0.0, "avg_r_per_trade_2x": 0.0,
            "avg_rr_1x": None, "avg_rr_2x": None, "pf_1x": 0.0, "pf_2x": 0.0,
            "max_dd_2x_r": 0.0, "sharpe_daily_2x": 0.0, "pos_years_2x": 0,
            "by_year_2x": {}, "by_symbol_2x": {}, "by_session_2x": {},
        }

    def _stats(arr: np.ndarray) -> tuple[float, float | None, float, float]:
        w = arr[arr > 0]; ls = arr[arr < 0]
        wr = 100.0 * len(w) / len(arr)
        avg_rr = float(w.mean() / abs(ls.mean())) if (len(w) > 0 and len(ls) > 0) else None
        pf = float(w.sum() / abs(ls.sum())) if len(ls) > 0 else 99.0
        return wr, avg_rr, min(pf, 99.0), float(arr.sum())

    wr1, rr1, pf1, net1 = _stats(r1)
    wr2, rr2, pf2, net2 = _stats(r2)
    eq = np.cumsum(r2); pk = np.maximum.accumulate(np.concatenate(([0.0], eq)))[1:]
    max_dd = float(np.max(pk - eq)) if len(eq) else 0.0

    day_pnl: dict[int, float] = {}
    for t_val, rv in zip(ts_arr, r2):
        dk = int(t_val) // 86_400
        day_pnl[dk] = day_pnl.get(dk, 0.0) + float(rv)
    dv = np.array(list(day_pnl.values()), dtype=np.float64)
    sharpe = float((dv.mean() / max(dv.std(), 1e-6)) * math.sqrt(252.0)) if len(dv) >= 5 else 0.0

    tpy = n / max(span_years, 0.25)
    tier = "HFT / Active Intraday" if tpy >= 500 else ("Active Swing" if tpy >= 100 else ("Selective" if tpy >= 30 else "Insufficient"))

    by_yr = {}
    for y in sorted(set(int(v) for v in years)):
        by_yr[str(y)] = round(float(r2[years == y].sum()), 2)
    pos_yrs = sum(1 for v in by_yr.values() if v > 0.0)

    by_sym = {}
    if syms is not None:
        sa = np.array(syms)
        for s in sorted(set(syms)):
            ms = sa == s
            by_sym[s] = {"trades": int(ms.sum()), "net_r_1x": round(float(r1[ms].sum()), 2), "net_r_2x": round(float(r2[ms].sum()), 2)}

    by_sess = {}
    if sessions is not None:
        snames = {0: "asia", 1: "london", 2: "ny", 3: "roll_offhours"}
        ssa = np.array(sessions)
        for sid, sn in snames.items():
            ms = ssa == sid
            if int(ms.sum()) > 0:
                by_sess[sn] = {"trades": int(ms.sum()), "net_r_1x": round(float(r1[ms].sum()), 2), "net_r_2x": round(float(r2[ms].sum()), 2)}

    return {
        "trades": int(n),
        "trades_per_year": round(tpy, 1),
        "trade_tier": tier,
        "win_rate_2x_pct": round(wr2, 2),
        "net_r_1x": round(net1, 2),
        "net_r_2x": round(net2, 2),
        "avg_r_per_trade_1x": round(net1 / n, 4),
        "avg_r_per_trade_2x": round(net2 / n, 4),
        "avg_rr_1x": round(rr1, 2) if rr1 is not None else None,
        "avg_rr_2x": round(rr2, 2) if rr2 is not None else None,
        "pf_1x": round(pf1, 3),
        "pf_2x": round(pf2, 3),
        "max_dd_2x_r": round(max_dd, 2),
        "sharpe_daily_2x": round(sharpe, 2),
        "pos_years_2x": int(pos_yrs),
        "by_year_2x": by_yr,
        "by_symbol_2x": by_sym,
        "by_session_2x": by_sess,
    }


def write_safetensors(path: pathlib.Path, tensors: dict[str, np.ndarray], metadata: dict[str, str]) -> int:
    header: dict[str, Any] = {"__metadata__": {k: str(v) for k, v in metadata.items()}}
    blobs: list[bytes] = []
    offset = 0
    for name, arr in tensors.items():
        c_arr = np.ascontiguousarray(arr, dtype=np.float32)
        raw = c_arr.tobytes()
        header[name] = {"dtype": "F32", "shape": list(c_arr.shape), "data_offsets": [offset, offset + len(raw)]}
        blobs.append(raw); offset += len(raw)
    hb = json.dumps(header, separators=(",", ":")).encode("utf-8")
    hb += b" " * ((8 - (len(hb) % 8)) % 8)
    with open(path, "wb") as f:
        f.write(struct.pack("<Q", len(hb)))
        f.write(hb)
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
        c_arr = np.ascontiguousarray(arr, dtype=np.float32)
        raw = c_arr.tobytes()
        dims = list(reversed(c_arr.shape)) if c_arr.ndim > 0 else [1]
        info = bytearray(_gs(name) + struct.pack("<I", len(dims)))
        for d in dims: info += struct.pack("<Q", int(d))
        info += struct.pack("<IQ", 0, rel_off)
        t_infos.append(bytes(info))
        pad = (32 - (len(raw) % 32)) % 32
        t_blobs.append(raw + b"\x00" * pad); rel_off += len(raw) + pad
    hdr = bytearray(b"GGUF" + struct.pack("<IQQ", 3, len(tensors), len(kv_chunks)))
    for c_k in kv_chunks: hdr += c_k
    for ti in t_infos: hdr += ti
    hdr += b"\x00" * ((32 - (len(hdr) % 32)) % 32)
    with open(path, "wb") as f:
        f.write(hdr)
        for b in t_blobs: f.write(b)
    return path.stat().st_size


def export_wave9_artifacts(
    teacher: NexusV11MacroMoETransformer,
    student: NexusV11EdgeProStudent,
    exit_net: dict[str, Any],
    exit_cfg: ExitPolicyCfg,
    operating_cfgs: dict[str, dict[str, Any]],
    oos_summary: dict[str, Any],
) -> dict[str, Any]:
    student_cpu = student.cpu().eval()
    teacher_cpu = teacher.cpu().eval()
    rng = np.random.default_rng(1109)
    sample_x = rng.normal(0.0, 1.0, size=(4, FEAT_DIM)).astype(np.float32)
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
        "version": "nexus-v11-wave9-edge-pro",
        "model_name": "Talyon-Nexus-v11-Wave9-SwiGLU-Dory-EdgePro",
        "feat_dim": FEAT_DIM,
        "n_freq": student_cpu.n_freq,
        "d_model": student_cpu.d_model,
        "n_loops": student_cpu.n_loops,
        "student_params": n_s_params,
        "teacher_params": n_t_params,
        "sl_atr_mult": SL_MULT,
        "tp_atr_mult": TP_MULT,
        "horizon_bars": HORIZON_BARS,
        "skip_roll_hours_utc": [21, 22, 23, 0],
        "operating_points": operating_cfgs,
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
            "min_bars_before_exit": exit_cfg.min_bars_before_exit,
            "flip_prob": exit_cfg.flip_prob,
            "flip_gap": exit_cfg.flip_gap,
            "cut_val_thresh": exit_cfg.cut_val_thresh,
            "profit_val_thresh": exit_cfg.profit_val_thresh,
            "min_lock_r": exit_cfg.min_lock_r,
            "be_trigger_r": exit_cfg.be_trigger_r,
            "trail_start_r": exit_cfg.trail_start_r,
            "trail_dist_r": exit_cfg.trail_dist_r,
            "runner_trigger_r": exit_cfg.runner_trigger_r,
            "runner_prob": exit_cfg.runner_prob,
            "runner_tp_r": exit_cfg.runner_tp_r,
            "l2_toxic_lock_thresh": 0.65,
            "partial_trigger_r": exit_cfg.partial_trigger_r,
            "partial_close_frac": exit_cfg.partial_close_frac,
            "value_net": {
                "feat_dim": EXIT_FEAT_DIM,
                "hidden_dim": int(exit_net["hidden_dim"]),
                "mean": [round(float(v), 6) for v in exit_net["mean"]],
                "std": [round(float(v), 6) for v in exit_net["std"]],
                "w1": [round(float(v), 6) for v in exit_net["w1"].reshape(-1)],
                "b1": [round(float(v), 6) for v in exit_net["b1"].reshape(-1)],
                "w2": [round(float(v), 6) for v in exit_net["w2"].reshape(-1)],
                "b2": round(float(exit_net["b2"]), 6),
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

    st_p = OUT_DIR / "nexus_v11_edge_pro.safetensors"
    st_sz = write_safetensors(st_p, st_tensors, {
        "architecture": "Talyon-Nexus-v11-Wave9-SwiGLU-Dory-EdgePro",
        "feat_dim": str(FEAT_DIM), "d_model": str(student_cpu.d_model),
        "n_loops": str(student_cpu.n_loops), "params": str(n_s_params), "license": "MIT",
    })

    gguf_p = OUT_DIR / "nexus_v11_edge_pro.gguf"
    gguf_sz = write_gguf_v3(gguf_p, {
        "general.architecture": "talyon-nexus-v11-edge-pro",
        "general.name": "Talyon-Nexus-v11-Wave9-SwiGLU-Dory-EdgePro",
        "general.license": "MIT",
        "nexus.feat_dim": FEAT_DIM, "nexus.d_model": student_cpu.d_model, "nexus.n_loops": student_cpu.n_loops,
    }, st_tensors)

    # Also export the full ~8.8M-param Frontier Transformer+MoE Teacher weights in SafeTensors!
    t_st_p = OUT_DIR / "nexus_v11_xl_teacher.safetensors"
    t_st_sz = write_safetensors(t_st_p, tsd, {
        "architecture": "Talyon-Nexus-v11-XL-MacroMoETransformer",
        "feat_dim": str(FEAT_DIM), "seq_len": str(SEQ_LEN), "seq_ch": str(SEQ_CH),
        "d_model": str(teacher_cpu.d_model), "n_loops": str(teacher_cpu.n_loops),
        "params": str(n_t_params), "license": "MIT",
    })

    return {
        "teacher_params": n_t_params,
        "student_params": n_s_params,
        "sym_err": sym_err,
        "student_json_kb": round(json_p.stat().st_size / 1024.0, 1),
        "student_safetensors_kb": round(st_sz / 1024.0, 1),
        "student_gguf_kb": round(gguf_sz / 1024.0, 1),
        "teacher_safetensors_mb": round(t_st_sz / (1024.0 * 1024.0), 2),
    }


# ------------------------------------------------------------------ 5. Dataset Loader & Training Engine

def load_wave9_markets() -> dict[str, dict[str, np.ndarray]]:
    root = pathlib.Path("/kaggle/input")
    env_h1 = os.environ.get("WAVE9_H1_NPZ", "").strip()
    env_m15 = os.environ.get("WAVE9_M15_NPZ", "").strip()
    env_macro = os.environ.get("WAVE9_MACRO_NPZ", "").strip()

    h1_npz = pathlib.Path(env_h1) if (env_h1 and pathlib.Path(env_h1).is_file()) else None
    m15_npz = pathlib.Path(env_m15) if (env_m15 and pathlib.Path(env_m15).is_file()) else None
    macro_npz = pathlib.Path(env_macro) if (env_macro and pathlib.Path(env_macro).is_file()) else None

    if (h1_npz is None or m15_npz is None or macro_npz is None) and root.exists():
        for p in root.rglob("*"):
            if not p.is_file():
                continue
            if h1_npz is None and p.name == "mega_24markets_h1.npz": h1_npz = p
            elif m15_npz is None and p.name == "mega_24markets_m15.npz": m15_npz = p
            elif macro_npz is None and p.name == "daily_45markets.npz": macro_npz = p

    macro_table = build_global_macro_table(macro_npz)
    print(f"Loaded strictly causal Daily Macro table ({len(macro_table)} indicators) from: {macro_npz}", flush=True)

    m15_by_sym: dict[str, dict[str, np.ndarray]] = {}
    if m15_npz is not None:
        print(f"Loading M15 intrabar microstructure archive: {m15_npz}", flush=True)
        zm = np.load(m15_npz, allow_pickle=False)
        for sym in sorted({k.split("__")[0] for k in zm.files if "__ts" in k}):
            m15_by_sym[sym] = {
                fld: zm[f"{sym}__{fld}"]
                for fld in ("ts", "o", "h", "l", "c", "tick_count", "median_spread", "tick_cvd")
                if f"{sym}__{fld}" in zm.files
            }
        print(f"  Loaded M15 microstructure for {len(m15_by_sym)} markets.", flush=True)

    panels: dict[str, dict[str, np.ndarray]] = {}
    if h1_npz is not None:
        print(f"Loading deduplicated 24-market H1 archive: {h1_npz}", flush=True)
        zh = np.load(h1_npz, allow_pickle=False)
        for sym in sorted({k.split("__")[0] for k in zh.files if "__ts" in k}):
            panel = build_symbol_base_panel(
                sym,
                zh[f"{sym}__ts"], zh[f"{sym}__o"], zh[f"{sym}__h"], zh[f"{sym}__l"], zh[f"{sym}__c"],
                zh[f"{sym}__tick_count"], zh[f"{sym}__median_spread"], zh[f"{sym}__tick_cvd"],
                m15_by_sym.get(sym), macro_table,
            )
            if panel is not None:
                panels[sym] = panel
                print(f"  [{sym:7s}] H1={len(panel['ts']):6,d} bars | M15={'YES' if sym in m15_by_sym else 'NO '} | med_2x_spr_r={float(np.median(panel['spr2x_r'])):.4f}", flush=True)

    print("Enriching synchronous Cross-Asset Peer Lead-Lag + Depth-2 Lévy Area + 72f + 48x12 Sequence...", flush=True)
    enrich_cross_asset_synchronous(panels)
    return panels


def _is_liquid_session(sym: str, ts_val: int) -> bool:
    if sym in CRYPTO_SYMS:
        return True
    hr = (ts_val // 3600) % 24
    return hr not in (21, 22, 23, 0)


def _gather_seq_batch(seq_sources: list[np.ndarray], sym_ids: np.ndarray, abs_idxs: np.ndarray) -> torch.Tensor:
    """Zero-copy-style fast batch gather of (B, 48, 12) causal sequences without duplicating 2GB RAM!"""
    B = len(abs_idxs)
    out = np.empty((B, SEQ_LEN, SEQ_CH), dtype=np.float32)
    offsets = np.arange(-SEQ_LEN + 1, 1, dtype=np.int64)
    # Group by symbol for vectorized fancy indexing
    for s_id in np.unique(sym_ids):
        mask = sym_ids == s_id
        bi = abs_idxs[mask]
        out[mask] = seq_sources[int(s_id)][bi[:, None] + offsets[None, :]]
    return torch.from_numpy(out)


def _update_ema(ema_model: nn.Module, model: nn.Module, decay: float = 0.992) -> None:
    with torch.no_grad():
        for p_e, p in zip(ema_model.parameters(), model.parameters()):
            p_e.mul_(decay).add_(p, alpha=1.0 - decay)


def fit_fold_models(
    panels: dict[str, dict[str, np.ndarray]],
    ts_train_end: int,
    seed: int,
) -> tuple[NexusV11MacroMoETransformer, list[Any], NexusV11EdgeProStudent, dict[str, Any], dict[str, np.ndarray]]:
    """Train ~8.8M-Param MoE Transformer + 4-Depth Recency-Weighted LightGBM + ~1.05M-Param EdgePro Student + ExitCritic v3 strictly on `ts_exit < ts_train_end`."""
    sym_list = sorted(panels.keys())
    seq_sources = [panels[s]["seq12_full"] for s in sym_list]

    X_l, sid_l, abs_l, lr2_l, sr2_l, lmfe_l, lmae_l, smfe_l, smae_l, w_l = [], [], [], [], [], [], [], [], [], []
    half_life_sec = 4.5 * 365.25 * 86_400.0
    ln2 = math.log(2.0)

    for s_id, sym in enumerate(sym_list):
        d = panels[sym]
        hr = (d["ts"] // 3600) % 24
        liq = np.ones(len(hr), dtype=bool) if sym in CRYPTO_SYMS else (~np.isin(hr, [21, 22, 23, 0]))
        m = (d["ts_exit"] < ts_train_end) & liq & (d["spr2x_r"] <= 0.24) & (d["spr_spike"] <= 2.25)
        idxs = np.flatnonzero(m)
        if len(idxs) < 250:
            continue
        age_sec = np.maximum(0.0, (ts_train_end - d["ts"][idxs]).astype(np.float64))
        w_rec = np.clip(np.exp(-ln2 * age_sec / half_life_sec), 0.25, 1.0).astype(np.float32)

        X_l.append(d["X"][idxs])
        sid_l.append(np.full(len(idxs), s_id, dtype=np.int32))
        abs_l.append((idxs + d["start"]).astype(np.int64))
        lr2_l.append(d["lr2"][idxs]); sr2_l.append(d["sr2"][idxs])
        lmfe_l.append(d["lmfe"][idxs]); lmae_l.append(d["lmae"][idxs])
        smfe_l.append(d["smfe"][idxs]); smae_l.append(d["smae"][idxs])
        w_l.append(w_rec)

    X_tr = np.concatenate(X_l)
    sid_tr = np.concatenate(sid_l)
    abs_tr = np.concatenate(abs_l)
    lr2_tr = np.clip(np.concatenate(lr2_l), -1.8, 2.6).astype(np.float32)
    sr2_tr = np.clip(np.concatenate(sr2_l), -1.8, 2.6).astype(np.float32)
    mm_tr = np.column_stack([
        np.concatenate(lmfe_l), np.concatenate(lmae_l),
        np.concatenate(smfe_l), np.concatenate(smae_l),
    ]).astype(np.float32)
    w_tr = np.concatenate(w_l)
    w_tr = (w_tr / np.mean(w_tr)).astype(np.float32)

    # 1. Train ~8.8M-Param NexusV11MacroMoETransformer with fp16 AMP, Recency Weights, QR-DQN + MFE/MAE + Weight EMA!
    torch.manual_seed(seed)
    teacher = NexusV11MacroMoETransformer(
        feat_dim=FEAT_DIM, seq_ch=SEQ_CH, d_model=384, n_layers=4, n_heads=6, d_ff_moe=448, n_experts=4, n_loops=6, dropout=0.16,
    ).to(DEVICE)
    ema_teacher = copy.deepcopy(teacher).eval()
    opt = torch.optim.AdamW(teacher.parameters(), lr=8e-4, weight_decay=8e-3, betas=(0.9, 0.98))
    epochs = 8 if torch.cuda.is_available() else 3
    bs = 1024 if torch.cuda.is_available() else 512
    per_ep_cap = 360_000 if torch.cuda.is_available() else 120_000
    total_steps = epochs * max(1, min(len(X_tr), per_ep_cap) // bs)
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=1.0e-3, total_steps=total_steps + 10, pct_start=0.15)
    scaler = torch.amp.GradScaler("cuda", enabled=USE_AMP)

    Q_np = np.column_stack([lr2_tr, sr2_tr]).astype(np.float32)
    Y_np = np.where(
        (lr2_tr > 0.25) & (lr2_tr > sr2_tr + 0.15), 0,
        np.where((sr2_tr > 0.25) & (sr2_tr > lr2_tr + 0.15), 1, 2),
    ).astype(np.int64)

    rng_t = np.random.default_rng(seed)
    for _ in range(epochs):
        teacher.train()
        perm = rng_t.permutation(len(X_tr))[: min(len(X_tr), per_ep_cap)]
        for i in range(0, len(perm), bs):
            idx = perm[i : i + bs]
            if len(idx) < 32:
                continue
            xb = torch.from_numpy(X_tr[idx]).to(DEVICE, non_blocking=True)
            sb = _gather_seq_batch(seq_sources, sid_tr[idx], abs_tr[idx]).to(DEVICE, non_blocking=True)
            qb = torch.from_numpy(Q_np[idx]).to(DEVICE, non_blocking=True)
            mmb = torch.from_numpy(mm_tr[idx]).to(DEVICE, non_blocking=True)
            yb = torch.from_numpy(Y_np[idx]).to(DEVICE, non_blocking=True)
            wb = torch.from_numpy(w_tr[idx]).to(DEVICE, non_blocking=True)

            opt.zero_grad(set_to_none=True)
            with torch.amp.autocast("cuda", dtype=torch.float16, enabled=USE_AMP):
                lf, qf, mmf, lm, qm, aux_moe = teacher(xb, sb)
                q_mean_f = qf.mean(dim=-1)
                q_mean_m = qm.mean(dim=-1)
                loss_pin = pinball_quantile_loss(qf, qb, wb)
                loss_hub = (F.smooth_l1_loss(q_mean_f, qb, beta=0.45, reduction="none").mean(dim=-1) * wb).mean()
                loss_mm = (F.smooth_l1_loss(mmf, mmb, beta=0.50, reduction="none").mean(dim=-1) * wb).mean()
                loss_ce = (F.cross_entropy(lf, yb, label_smoothing=0.03, reduction="none") * wb).mean()
                loss_dd = 0.25 * F.smooth_l1_loss(q_mean_m, q_mean_f.detach(), beta=0.45) + 0.12 * F.kl_div(
                    F.log_softmax(lm, dim=-1), F.softmax(lf.detach(), dim=-1), reduction="batchmean"
                )
                loss = 1.15 * loss_hub + 0.90 * loss_pin + 0.25 * loss_mm + 0.40 * loss_ce + loss_dd + 0.02 * aux_moe

            scaler.scale(loss).backward()
            scaler.unscale_(opt)
            torch.nn.utils.clip_grad_norm_(teacher.parameters(), 1.0)
            scaler.step(opt)
            scaler.update()
            sched.step()
            _update_ema(ema_teacher, teacher, decay=0.992)

    del teacher
    teacher = ema_teacher.eval()

    # 2. Train 4-Depth Recency-Weighted Sign-Balanced LightGBM Ensemble (depths 4, 6, 8, 10)
    rng_g = np.random.default_rng(seed + 101)
    cap_g = min(len(X_tr), 240_000)
    g_idx = rng_g.choice(len(X_tr), size=cap_g, replace=False) if len(X_tr) > cap_g else np.arange(len(X_tr))
    Xg = np.vstack([X_tr[g_idx], X_tr[g_idx] * SIGN_MASK_72])
    yg = np.concatenate([lr2_tr[g_idx], sr2_tr[g_idx]])
    wg = np.concatenate([w_tr[g_idx], w_tr[g_idx]])
    lgb_models = []
    for k, (md, nl, ne, lr) in enumerate([
        (4, 15, 220, 0.045),
        (6, 31, 240, 0.038),
        (8, 63, 220, 0.032),
        (10, 95, 180, 0.028),
    ]):
        if HAS_LGB:
            mdl = lgb.LGBMRegressor(
                objective="huber", alpha=0.5, max_depth=md, num_leaves=nl, n_estimators=ne,
                learning_rate=lr, min_child_samples=120, subsample=0.8, colsample_bytree=0.72,
                reg_lambda=8.0, random_state=seed + 30 * k, n_jobs=-1, verbose=-1,
            )
            mdl.fit(Xg, yg, sample_weight=wg)
        else:
            mdl = HistGradientBoostingRegressor(max_depth=md, max_leaf_nodes=nl, max_iter=160, learning_rate=lr, l2_regularization=8.0, random_state=seed + 30 * k)
            mdl.fit(Xg, yg, sample_weight=wg)
        lgb_models.append(mdl)

    # 3. Distill ~1.05M-Param Pure-Rust `NexusV11EdgeProStudent` (with 25% independent M15/Peer/Macro Modality Dropout!)
    cap_d = min(len(X_tr), 300_000 if torch.cuda.is_available() else 120_000)
    d_idx = rng_g.choice(len(X_tr), size=cap_d, replace=False) if len(X_tr) > cap_d else np.arange(len(X_tr))
    X_dist = X_tr[d_idx]; sid_dist = sid_tr[d_idx]; abs_dist = abs_tr[d_idx]; w_dist = w_tr[d_idx]

    t_logits_l, t_q_l, t_cvar_l, t_mfe_l = [], [], [], []
    with torch.no_grad():
        for i in range(0, len(X_dist), 2048):
            xb = torch.from_numpy(X_dist[i : i + 2048]).to(DEVICE)
            sb = _gather_seq_batch(seq_sources, sid_dist[i : i + 2048], abs_dist[i : i + 2048]).to(DEVICE)
            with torch.amp.autocast("cuda", dtype=torch.float16, enabled=USE_AMP):
                lf, qf, mmf, _, _, _ = teacher(xb, sb)
            t_logits_l.append(lf.float().cpu().numpy())
            t_q_l.append(qf.float().mean(dim=-1).cpu().numpy())
            t_cvar_l.append((0.5 * (qf[:, :, 0] + qf[:, :, 1])).float().cpu().numpy())
            t_mfe_l.append(mmf[:, [0, 2]].float().cpu().numpy())
    t_logits = np.vstack(t_logits_l)
    t_q_nn = np.vstack(t_q_l)
    t_cvar = np.vstack(t_cvar_l).astype(np.float32)
    t_mfe = np.vstack(t_mfe_l).astype(np.float32)

    g_qb = np.mean([m.predict(X_dist) for m in lgb_models], axis=0)
    g_qs = np.mean([m.predict(X_dist * SIGN_MASK_72) for m in lgb_models], axis=0)
    t_q_ens = (0.50 * t_q_nn + 0.50 * np.column_stack([g_qb, g_qs])).astype(np.float32)
    t_probs_soft = torch.softmax(torch.from_numpy(t_logits) / 1.15, dim=-1).numpy().astype(np.float32)

    torch.manual_seed(seed + 505)
    student = NexusV11EdgeProStudent(feat_dim=FEAT_DIM, n_freq=6, d_model=256, n_loops=6).to(DEVICE)
    ema_student = copy.deepcopy(student).eval()
    opt_s = torch.optim.AdamW(student.parameters(), lr=1.4e-3, weight_decay=4e-3)
    s_epochs = 14 if torch.cuda.is_available() else 5
    s_bs = 2048
    sched_s = torch.optim.lr_scheduler.CosineAnnealingLR(opt_s, T_max=s_epochs, eta_min=1e-4)
    scaler_s = torch.amp.GradScaler("cuda", enabled=USE_AMP)

    Xd_t = torch.from_numpy(X_dist)
    Pd_t = torch.from_numpy(t_probs_soft)
    Qd_t = torch.from_numpy(t_q_ens)
    Cv_t = torch.from_numpy(t_cvar)
    Mf_t = torch.from_numpy(t_mfe)
    Qt_t = torch.from_numpy(Q_np[d_idx])
    Wd_t = torch.from_numpy(w_dist)

    for _ in range(s_epochs):
        student.train()
        perm = torch.randperm(len(Xd_t))
        for i in range(0, len(perm), s_bs):
            idx = perm[i : i + s_bs]
            xb = Xd_t[idx].to(DEVICE, non_blocking=True).clone()
            wb = Wd_t[idx].to(DEVICE, non_blocking=True)
            # 25% independent modality dropout on M15 [42:48], Peer [48:58], Macro [58:66]
            m_m15 = (torch.rand(len(xb), 1, device=DEVICE) < 0.25)
            m_peer = (torch.rand(len(xb), 1, device=DEVICE) < 0.25)
            m_mac = (torch.rand(len(xb), 1, device=DEVICE) < 0.25)
            xb[:, 42:48] = torch.where(m_m15, torch.zeros_like(xb[:, 42:48]), xb[:, 42:48])
            xb[:, 48:58] = torch.where(m_peer, torch.zeros_like(xb[:, 48:58]), xb[:, 48:58])
            xb[:, 58:66] = torch.where(m_mac, torch.zeros_like(xb[:, 58:66]), xb[:, 58:66])

            opt_s.zero_grad(set_to_none=True)
            with torch.amp.autocast("cuda", dtype=torch.float16, enabled=USE_AMP):
                sl, sq, scv, smf = student(xb)
                loss_kl = (F.kl_div(F.log_softmax(sl, dim=-1), Pd_t[idx].to(DEVICE), reduction="none").sum(dim=-1) * wb).mean()
                loss_qd = (F.smooth_l1_loss(sq, Qd_t[idx].to(DEVICE), beta=0.30, reduction="none").mean(dim=-1) * wb).mean()
                loss_qt = (F.smooth_l1_loss(sq, Qt_t[idx].to(DEVICE), beta=0.45, reduction="none").mean(dim=-1) * wb).mean()
                loss_cv = (F.smooth_l1_loss(scv, Cv_t[idx].to(DEVICE), beta=0.40, reduction="none").mean(dim=-1) * wb).mean()
                loss_mf = (F.smooth_l1_loss(smf, Mf_t[idx].to(DEVICE), beta=0.50, reduction="none").mean(dim=-1) * wb).mean()
                loss_s = 1.25 * loss_qd + 0.35 * loss_qt + 0.55 * loss_kl + 0.30 * loss_cv + 0.20 * loss_mf
            scaler_s.scale(loss_s).backward()
            scaler_s.unscale_(opt_s)
            torch.nn.utils.clip_grad_norm_(student.parameters(), 1.0)
            scaler_s.step(opt_s)
            scaler_s.update()
            _update_ema(ema_student, student, decay=0.990)
        sched_s.step()

    del student
    student = ema_student.eval()

    # 4. Score all bars with distilled EdgePro Student (fast!) to train `DoryExitCritic v3` strictly on `ts_exit < ts_train_end`
    train_probs: dict[str, np.ndarray] = {}
    with torch.no_grad():
        for sym, d in panels.items():
            X_s = d["X"]
            ps_l = []
            for i in range(0, len(X_s), 8192):
                with torch.amp.autocast("cuda", dtype=torch.float16, enabled=USE_AMP):
                    sl, _, _, _ = student(torch.from_numpy(X_s[i : i + 8192]).to(DEVICE))
                ps_l.append(F.softmax(sl.float(), dim=-1).cpu().numpy())
            train_probs[sym] = np.vstack(ps_l)

    exit_net = train_exit_critic_v3(panels, train_probs, ts_train_end, seed + 707)
    return teacher, lgb_models, student, exit_net, train_probs


def score_subset(
    panels: dict[str, dict[str, np.ndarray]],
    idxs_by_sym: dict[str, np.ndarray],
    teacher: NexusV11MacroMoETransformer,
    lgb_models: list[Any],
    student: NexusV11EdgeProStudent,
    probs_full_by_sym: dict[str, np.ndarray],
    use_student_only: bool = False,
) -> dict[str, dict[str, np.ndarray]]:
    out: dict[str, dict[str, np.ndarray]] = {}
    teacher.eval(); student.eval()
    for sym, idxs in idxs_by_sym.items():
        if len(idxs) == 0:
            continue
        d = panels[sym]
        probs_full = probs_full_by_sym[sym]
        X_sub = d["X"][idxs]
        if use_student_only:
            with torch.no_grad():
                ql, cvl, mfl = [], [], []
                for i in range(0, len(X_sub), 8192):
                    with torch.amp.autocast("cuda", dtype=torch.float16, enabled=USE_AMP):
                        _, sq, scv, smf = student(torch.from_numpy(X_sub[i : i + 8192]).to(DEVICE))
                    ql.append(sq.float().cpu().numpy())
                    cvl.append(scv.float().cpu().numpy())
                    mfl.append(smf.float().cpu().numpy())
                q_ens = np.vstack(ql); cvar = np.vstack(cvl); mfe = np.vstack(mfl)
            out[sym] = {
                "q": q_ens, "cvar": cvar, "mfe": mfe,
                "std": np.zeros_like(q_ens),
                "agree": np.ones(len(idxs), dtype=bool),
                "probs_full": probs_full,
            }
        else:
            abs_i = (idxs + d["start"]).astype(np.int64)
            seq_src = [d["seq12_full"]]
            sids = np.zeros(len(idxs), dtype=np.int32)
            with torch.no_grad():
                q6_l, q3_l, cv_l, mf_l = [], [], [], []
                for i in range(0, len(X_sub), 2048):
                    xb = torch.from_numpy(X_sub[i : i + 2048]).to(DEVICE)
                    sb = _gather_seq_batch(seq_src, sids[i : i + 2048], abs_i[i : i + 2048]).to(DEVICE)
                    with torch.amp.autocast("cuda", dtype=torch.float16, enabled=USE_AMP):
                        _, qf, mmf, _, qm, _ = teacher(xb, sb)
                    q6_l.append(qf.float().mean(dim=-1).cpu().numpy())
                    q3_l.append(qm.float().mean(dim=-1).cpu().numpy())
                    cv_l.append((0.5 * (qf[:, :, 0] + qf[:, :, 1])).float().cpu().numpy())
                    mf_l.append(mmf[:, [0, 2]].float().cpu().numpy())
                q_nn = np.vstack(q6_l); q_mid = np.vstack(q3_l)
                cvar = np.vstack(cv_l); mfe = np.vstack(mf_l)
            g_b = np.stack([m.predict(X_sub) for m in lgb_models], axis=0)
            g_s = np.stack([m.predict(X_sub * SIGN_MASK_72) for m in lgb_models], axis=0)
            q_gb = np.column_stack([g_b.mean(axis=0), g_s.mean(axis=0)]).astype(np.float32)
            q_std = np.column_stack([g_b.std(axis=0), g_s.std(axis=0)]).astype(np.float32)
            q_ens = (0.50 * q_nn + 0.50 * q_gb).astype(np.float32)
            # Loop agreement (K=3 vs K=6) + neural/GBDT sign agreement
            s6 = np.where(q_nn[:, 0] > q_nn[:, 1], 1, -1)
            s3 = np.where(q_mid[:, 0] > q_mid[:, 1], 1, -1)
            agree = (s6 == s3)
            out[sym] = {"q": q_ens, "cvar": cvar, "mfe": mfe, "std": q_std, "agree": agree, "probs_full": probs_full}
    return out


def _compute_util(sc: dict[str, np.ndarray], lk: int, unc_pen: float, cvar_pen: float, mfe_w: float) -> tuple[float, float]:
    qb = float(sc["q"][lk, 0]) - unc_pen * float(sc["std"][lk, 0]) - cvar_pen * max(0.0, -float(sc["cvar"][lk, 0]) - 0.55) + mfe_w * (float(sc["mfe"][lk, 0]) - 1.2)
    qs = float(sc["q"][lk, 1]) - unc_pen * float(sc["std"][lk, 1]) - cvar_pen * max(0.0, -float(sc["cvar"][lk, 1]) - 0.55) + mfe_w * (float(sc["mfe"][lk, 1]) - 1.2)
    return qb, qs


def _eval_stream(
    panels: dict[str, dict[str, np.ndarray]],
    stream_scores: dict[str, dict[str, np.ndarray]],
    idxs_by_sym: dict[str, np.ndarray],
    edge_thr: float,
    max_2x_spr_r: float,
    unc_pen: float,
    cvar_pen: float,
    mfe_w: float,
    require_loop_agree: bool,
    use_session_gate: bool,
    exit_net: dict[str, Any] | None,
    exit_cfg: ExitPolicyCfg | None,
    sym_hurdles: dict[str, float] | None = None,
    span_years: float = 1.0,
    pre_events: list[tuple[int, str, int, int]] | None = None,
) -> dict[str, Any]:
    if pre_events is None:
        events = []
        for sym, idxs in idxs_by_sym.items():
            ts_arr = panels[sym]["ts"]
            for lk, br in enumerate(idxs):
                events.append((int(ts_arr[br]), sym, int(br), lk))
        events.sort(key=lambda e: e[0])
    else:
        events = pre_events

    open_until: dict[str, int] = {}
    r1_l, r2_l, yr_l, ts_l, sym_l, sess_l = [], [], [], [], [], []
    for ts_now, sym, bar_rel, lk in events:
        if ts_now < open_until.get(sym, -1):
            continue
        d = panels[sym]
        if use_session_gate:
            if not _is_liquid_session(sym, ts_now):
                continue
            if float(d["spr2x_r"][bar_rel]) > max_2x_spr_r or float(d["spr_spike"][bar_rel]) > 2.25:
                continue
        sc = stream_scores[sym]
        if require_loop_agree and not bool(sc["agree"][lk]):
            continue
        qb, qs = _compute_util(sc, lk, unc_pen, cvar_pen, mfe_w)
        thr_sym = edge_thr + (sym_hurdles.get(sym, 0.0) if sym_hurdles else 0.0)
        side = 1 if (qb >= thr_sym and qb > qs + 0.02) else (-1 if (qs >= thr_sym and qs > qb + 0.02) else 0)
        if side == 0:
            continue
        r1, r2, ex_ts = simulate_trade_dynamic(d, bar_rel, side, sc["probs_full"], exit_net, exit_cfg)
        open_until[sym] = ex_ts
        r1_l.append(r1); r2_l.append(r2)
        yr_l.append(time.gmtime(ts_now).tm_year)
        ts_l.append(ts_now); sym_l.append(sym)
        hr = (ts_now // 3600) % 24
        sess_l.append(3 if (hr >= 21 or hr < 1) else (0 if hr < 7 else (1 if hr < 13 else 2)))

    return score_trades(
        np.array(r1_l, dtype=np.float64), np.array(r2_l, dtype=np.float64),
        np.array(yr_l, dtype=np.int32), np.array(ts_l, dtype=np.int64),
        span_years=span_years, syms=sym_l, sessions=sess_l,
    )


def calibrate_on_year(
    panels: dict[str, dict[str, np.ndarray]],
    cal_scores: dict[str, dict[str, np.ndarray]],
    cal_idxs: dict[str, np.ndarray],
    exit_net: dict[str, Any],
    target_min_t: int,
    target_max_t: int,
    is_student: bool = False,
) -> tuple[float, float, float, float, float, bool, ExitPolicyCfg, dict[str, float]]:
    """Strictly purged calibration on unseen `yr - 1` ONLY (including Empirical Bayes per-market hurdles!)."""
    spr_grid = [0.14, 0.18, 0.24]
    unc_grid = [0.0] if is_student else [0.0, 0.15]
    risk_grid = [(0.0, 0.0), (0.08, 0.03), (0.14, 0.05)]  # (cvar_pen, mfe_w)

    exit_presets = [
        ExitPolicyCfg(min_bars_before_exit=3, flip_prob=0.56, flip_gap=0.18, cut_val_thresh=-0.22, profit_val_thresh=-0.30, min_lock_r=1.35, be_trigger_r=1.15, partial_trigger_r=0.0, partial_close_frac=0.0, trail_start_r=1.65, trail_dist_r=0.75, runner_trigger_r=1.70, runner_prob=0.38, runner_tp_r=3.50),
        ExitPolicyCfg(min_bars_before_exit=3, flip_prob=0.58, flip_gap=0.20, cut_val_thresh=-0.24, profit_val_thresh=-0.32, min_lock_r=1.30, be_trigger_r=1.15, partial_trigger_r=1.65, partial_close_frac=0.30, trail_start_r=1.70, trail_dist_r=0.75, runner_trigger_r=1.75, runner_prob=0.38, runner_tp_r=3.50),
        ExitPolicyCfg(min_bars_before_exit=4, flip_prob=0.62, flip_gap=0.22, cut_val_thresh=-0.28, profit_val_thresh=-0.35, min_lock_r=1.45, be_trigger_r=1.25, partial_trigger_r=0.0, partial_close_frac=0.0, trail_start_r=1.80, trail_dist_r=0.80, runner_trigger_r=1.80, runner_prob=0.36, runner_tp_r=3.60),
        ExitPolicyCfg(min_bars_before_exit=4, flip_prob=0.99, flip_gap=0.99, cut_val_thresh=-2.50, profit_val_thresh=-2.50, min_lock_r=9.90, be_trigger_r=1.30, partial_trigger_r=0.0, partial_close_frac=0.0, trail_start_r=1.85, trail_dist_r=0.80, runner_trigger_r=1.75, runner_prob=0.36, runner_tp_r=3.50),
    ]

    max_s = max(spr_grid)
    q_vals_cal: list[float] = []
    cand_events: list[tuple[int, str, int, int]] = []
    for sym, idxs in cal_idxs.items():
        d = panels[sym]; sc = cal_scores[sym]
        ts_arr = d["ts"]; spr_arr = d["spr2x_r"]; spk_arr = d["spr_spike"]
        q_arr = sc["q"]; ag_arr = sc["agree"]
        for lk, br in enumerate(idxs):
            bri = int(br); t_v = int(ts_arr[bri])
            if not _is_liquid_session(sym, t_v):
                continue
            if float(spr_arr[bri]) > max_s or float(spk_arr[bri]) > 2.25:
                continue
            if (not is_student) and (not bool(ag_arr[lk])):
                continue
            qb0 = float(q_arr[lk, 0]); qs0 = float(q_arr[lk, 1])
            if abs(qb0 - qs0) > 0.02:
                q_vals_cal.append(max(qb0, qs0))
                cand_events.append((t_v, sym, bri, lk))
    cand_events.sort(key=lambda e: e[0])

    q_arr_all = np.array(q_vals_cal, dtype=np.float64) if q_vals_cal else np.array([0.0, 0.03, 0.06])
    quant_grid = [round(float(v), 4) for v in np.quantile(q_arr_all, [0.45, 0.58, 0.68, 0.76, 0.83, 0.88, 0.92, 0.95, 0.975])]
    edge_grid = sorted(set(quant_grid + [0.00, 0.02, 0.05]))

    # Step 1: fast entry threshold + distributional risk penalty search
    base_exit = exit_presets[0]
    top_entries, fallback_entries = [], []
    for cvar_p, mfe_w in risk_grid:
        for edge_thr in edge_grid:
            for max_spr in spr_grid:
                for unc_p in unc_grid:
                    m = _eval_stream(
                        panels, cal_scores, cal_idxs,
                        edge_thr=edge_thr, max_2x_spr_r=max_spr, unc_pen=unc_p,
                        cvar_pen=cvar_p, mfe_w=mfe_w,
                        require_loop_agree=not is_student, use_session_gate=True,
                        exit_net=exit_net, exit_cfg=base_exit, span_years=1.0, pre_events=cand_events,
                    )
                    tr = m["trades"]
                    in_band = (target_min_t <= tr <= target_max_t)
                    band_pen = 0.0 if in_band else -abs(tr - (target_min_t if tr < target_min_t else target_max_t)) * 0.12
                    rr_bonus = 1.25 if (m["avg_rr_2x"] or 1.0) >= 1.60 else 0.80
                    obj = m["net_r_2x"] * rr_bonus - 0.18 * m["max_dd_2x_r"] + band_pen
                    item = (obj, edge_thr, max_spr, unc_p, cvar_p, mfe_w, not is_student)
                    fallback_entries.append(item)
                    if tr >= max(30, int(target_min_t * 0.45)):
                        top_entries.append(item)

    ranked = top_entries if top_entries else fallback_entries
    ranked.sort(key=lambda x: x[0], reverse=True)

    best_score = -1e18
    best_cfg = (float(np.quantile(q_arr_all, 0.85)), 0.18, 0.0, 0.08, 0.03, not is_student, exit_presets[0], {})
    for _, edge_thr, max_spr, unc_p, cvar_p, mfe_w, req_ag in ranked[:3]:
        for ex_cfg in exit_presets:
            m = _eval_stream(
                panels, cal_scores, cal_idxs,
                edge_thr=edge_thr, max_2x_spr_r=max_spr, unc_pen=unc_p,
                cvar_pen=cvar_p, mfe_w=mfe_w,
                require_loop_agree=req_ag, use_session_gate=True,
                exit_net=exit_net, exit_cfg=ex_cfg, span_years=1.0, pre_events=cand_events,
            )
            tr = m["trades"]
            in_band = (target_min_t <= tr <= target_max_t)
            band_pen = 0.0 if in_band else -abs(tr - (target_min_t if tr < target_min_t else target_max_t)) * 0.12
            rr_bonus = 1.25 if (m["avg_rr_2x"] or 1.0) >= 1.60 else 0.80
            obj = m["net_r_2x"] * rr_bonus - 0.18 * m["max_dd_2x_r"] + band_pen
            if obj > best_score:
                best_score = obj
                # Strictly causal Empirical Bayes market-adaptive hurdle computed ONLY on `yr - 1`!
                eb_hurdles: dict[str, float] = {}
                for s_k, s_v in m["by_symbol_2x"].items():
                    n_s = int(s_v["trades"])
                    eb_mu = float(s_v["net_r_2x"]) / (n_s + 25.0)
                    if eb_mu < -0.025:
                        eb_hurdles[s_k] = round(min(0.06, -eb_mu * 0.45), 4)
                best_cfg = (edge_thr, max_spr, unc_p, cvar_p, mfe_w, req_ag, ex_cfg, eb_hurdles)
    return best_cfg


def run_wave9() -> None:
    t0 = time.time()
    print(f"=== Wave 9 XL: ~8.8M MacroMoETransformer + QR-DQN + MFE/MAE + Daily Macro + ~1.05M Rust EdgePro on {DEVICE} (AMP={USE_AMP}, LGB={HAS_LGB}) ===", flush=True)
    run_causality_gate()
    panels = load_wave9_markets()
    if not panels:
        raise RuntimeError("No market panels loaded!")

    years_eval = [2021, 2022, 2023, 2024, 2025, 2026]
    tiers = {
        "hft_active": (600, 1800),
        "active_swing": (180, 440),
        "selective_alpha": (60, 160),
    }

    teacher_stream_by_yr: dict[int, tuple] = {}
    student_stream_by_yr: dict[int, tuple] = {}
    final_prod_artifacts = None

    for test_yr in years_eval:
        ft0 = time.time()
        ts_cal_start = int(dt.datetime(test_yr - 1, 1, 1, tzinfo=dt.timezone.utc).timestamp())
        ts_test_start = int(dt.datetime(test_yr, 1, 1, tzinfo=dt.timezone.utc).timestamp())
        ts_test_end = int(dt.datetime(test_yr + 1, 1, 1, tzinfo=dt.timezone.utc).timestamp())

        teacher, lgb_models, student, exit_net, probs_full_by_sym = fit_fold_models(panels, ts_cal_start, seed=90300 + test_yr)

        cal_idxs = {sym: np.flatnonzero((d["ts"] >= ts_cal_start) & (d["ts_exit"] < ts_test_start)) for sym, d in panels.items()}
        test_idxs = {sym: np.flatnonzero((d["ts"] >= ts_test_start) & (d["ts"] < ts_test_end)) for sym, d in panels.items()}
        cal_idxs = {s: v for s, v in cal_idxs.items() if len(v) > 0}
        test_idxs = {s: v for s, v in test_idxs.items() if len(v) > 0}

        cal_t = score_subset(panels, cal_idxs, teacher, lgb_models, student, probs_full_by_sym, use_student_only=False)
        test_t = score_subset(panels, test_idxs, teacher, lgb_models, student, probs_full_by_sym, use_student_only=False)
        cal_s = score_subset(panels, cal_idxs, teacher, lgb_models, student, probs_full_by_sym, use_student_only=True)
        test_s = score_subset(panels, test_idxs, teacher, lgb_models, student, probs_full_by_sym, use_student_only=True)

        t_cfgs, s_cfgs = {}, {}
        for tname, (tmin, tmax) in tiers.items():
            t_cfgs[tname] = calibrate_on_year(panels, cal_t, cal_idxs, exit_net, tmin, tmax, is_student=False)
            s_cfgs[tname] = calibrate_on_year(panels, cal_s, cal_idxs, exit_net, tmin, tmax, is_student=True)

        teacher_stream_by_yr[test_yr] = (test_t, test_idxs, exit_net, t_cfgs)
        student_stream_by_yr[test_yr] = (test_s, test_idxs, exit_net, s_cfgs)

        for tname in ("hft_active", "active_swing"):
            et, ms, up, cp, mw, ra, exc, ebh = t_cfgs[tname]
            mt = _eval_stream(panels, test_t, test_idxs, et, ms, up, cp, mw, ra, True, exit_net, exc, ebh, 1.0)
            ets, mss, ups, cps, mws, ras, excs, ebhs = s_cfgs[tname]
            ms_r = _eval_stream(panels, test_s, test_idxs, ets, mss, ups, cps, mws, ras, True, exit_net, excs, ebhs, 1.0)
            print(
                f"  [FOLD {test_yr} {tname:12s}] Teacher9M: {mt['net_r_2x']:+7.2f}R (1x={mt['net_r_1x']:+7.2f}R, {mt['trades']:4d}t, AvgRR={mt['avg_rr_2x']}) "
                f"| EdgePro1M: {ms_r['net_r_2x']:+7.2f}R ({ms_r['trades']:4d}t, AvgRR={ms_r['avg_rr_2x']}) | {time.time()-ft0:.1f}s",
                flush=True,
            )

        if test_yr == 2026:
            final_prod_artifacts = (teacher, student, exit_net, s_cfgs)
        else:
            del teacher, student
        del lgb_models
        gc.collect()
        if torch.cuda.is_available():
            torch.cuda.empty_cache()

    def _run_6yr_continuous(stream_by_yr: dict, tier_name: str, mode: str) -> dict[str, Any]:
        use_gate = mode != "static_ungated"
        use_exit = mode in ("dynamic_exit_v3", "wave9_full_dual_loop")
        use_learner = mode == "wave9_full_dual_loop"
        use_eb = mode in ("dynamic_exit_v3", "wave9_full_dual_loop")

        graph = LearnerMemoryGraph()
        pending: list[LearnerEpisode] = []
        open_until: dict[str, int] = {}
        r1_l, r2_l, yr_l, ts_l, sym_l, sess_l = [], [], [], [], [], []
        last_dream = 0

        for yr in years_eval:
            if yr not in stream_by_yr:
                continue
            sc_map, idxs_map, exit_net, cfgs = stream_by_yr[yr]
            edge_thr, max_spr, unc_p, cvar_p, mfe_w, req_ag, ex_cfg, eb_hurdles = cfgs[tier_name]
            events = []
            for sym, idxs in idxs_map.items():
                ts_arr = panels[sym]["ts"]
                for lk, br in enumerate(idxs):
                    events.append((int(ts_arr[br]), sym, int(br), lk))
            events.sort(key=lambda e: e[0])

            for ts_now, sym, bar_rel, lk in events:
                if use_learner and pending:
                    keep = []
                    for ep in pending:
                        if ep.exit_ts <= ts_now:
                            graph.ingest_settled_trade(ep, ts_now)
                        else:
                            keep.append(ep)
                    pending = keep
                    if ts_now - last_dream >= 86_400 and graph.episodes:
                        graph.dream(ts_now)
                        last_dream = ts_now
                if ts_now < open_until.get(sym, -1):
                    continue
                d = panels[sym]
                if use_gate:
                    if not _is_liquid_session(sym, ts_now):
                        continue
                    if float(d["spr2x_r"][bar_rel]) > max_spr or float(d["spr_spike"][bar_rel]) > 2.25:
                        continue
                sc = sc_map[sym]
                if req_ag and not bool(sc["agree"][lk]):
                    continue
                qb, qs = _compute_util(sc, lk, unc_p, cvar_p, mfe_w)
                x72 = d["X"][bar_rel]
                hr = (ts_now // 3600) % 24
                sess = 3 if (hr >= 21 or hr < 1) else (0 if hr < 7 else (1 if hr < 13 else 2))
                vol_b = 0 if x72[13] < -0.25 else (1 if x72[13] < 0.15 else (2 if x72[13] < 0.45 else 3))
                fp8 = x72[[0, 2, 7, 8, 11, 13, 14, 16]].astype(np.float32)
                if use_learner:
                    mem = graph.retrieve_context(sym, sess, vol_b, fp8, ts_now)
                    qb, qs = dory_learner_veto_adjust(qb, qs, mem)
                thr_sym = edge_thr + (eb_hurdles.get(sym, 0.0) if use_eb else 0.0)
                side = 1 if (qb >= thr_sym and qb > qs + 0.02) else (-1 if (qs >= thr_sym and qs > qb + 0.02) else 0)
                if side == 0:
                    continue
                r1, r2, ex_ts = simulate_trade_dynamic(d, bar_rel, side, sc["probs_full"], exit_net if use_exit else None, ex_cfg if use_exit else None)
                open_until[sym] = ex_ts
                r1_l.append(r1); r2_l.append(r2)
                yr_l.append(time.gmtime(ts_now).tm_year)
                ts_l.append(ts_now); sym_l.append(sym); sess_l.append(sess)
                if use_learner:
                    pending.append(LearnerEpisode(sym, sess, vol_b, side, r2, max(0.0, r1 - r2), ex_ts, fp8))

        span_yrs = max(1.0, (max(ts_l) - min(ts_l)) / (365.25 * 86400.0)) if len(ts_l) >= 2 else 6.0
        return score_trades(
            np.array(r1_l, dtype=np.float64), np.array(r2_l, dtype=np.float64),
            np.array(yr_l, dtype=np.int32), np.array(ts_l, dtype=np.int64),
            span_years=span_yrs, syms=sym_l, sessions=sess_l,
        )

    teacher_res, student_res = {}, {}
    print("\n=== WAVE 9 XL STRICT 6-YEAR UNSEEN WALK-FORWARD RESULTS (2021-2026) ===", flush=True)
    for tname in tiers:
        teacher_res[tname] = {}
        student_res[tname] = {}
        for mode in ("static_ungated", "static_gated", "dynamic_exit_v3", "wave9_full_dual_loop"):
            rt = _run_6yr_continuous(teacher_stream_by_yr, tname, mode)
            rs = _run_6yr_continuous(student_stream_by_yr, tname, mode)
            teacher_res[tname][mode] = rt
            student_res[tname][mode] = rs
            print(
                f"  [TEACHER9M {tname:15s} | {mode:20s}] 1x={rt['net_r_1x']:+8.2f}R | 2x={rt['net_r_2x']:+8.2f}R | "
                f"{rt['trades']:5d}t ({rt['trades_per_year']:6.1f}/yr) | AvgRR={rt['avg_rr_2x']} | E[R]={rt['avg_r_per_trade_2x']:+.4f} | "
                f"MaxDD={rt['max_dd_2x_r']:6.2f}R | Sh={rt['sharpe_daily_2x']:+.2f} | Yrs={rt['pos_years_2x']}/6",
                flush=True,
            )
            if mode in ("dynamic_exit_v3", "wave9_full_dual_loop"):
                print(
                    f"  [EDGEPRO1M {tname:15s} | {mode:20s}] 1x={rs['net_r_1x']:+8.2f}R | 2x={rs['net_r_2x']:+8.2f}R | "
                    f"{rs['trades']:5d}t ({rs['trades_per_year']:6.1f}/yr) | AvgRR={rs['avg_rr_2x']} | E[R]={rs['avg_r_per_trade_2x']:+.4f} | "
                    f"MaxDD={rs['max_dd_2x_r']:6.2f}R | Sh={rs['sharpe_daily_2x']:+.2f} | Yrs={rs['pos_years_2x']}/6",
                    flush=True,
                )

    export_info = {}
    if final_prod_artifacts is not None:
        prod_teacher, prod_student, prod_exit_net, prod_cfgs = final_prod_artifacts
        op_json = {
            tn: {
                "edge_thr": round(float(prod_cfgs[tn][0]), 4),
                "max_2x_spr_r": round(float(prod_cfgs[tn][1]), 4),
                "cvar_pen": round(float(prod_cfgs[tn][3]), 4),
                "mfe_w": round(float(prod_cfgs[tn][4]), 4),
                "max_spread_spike": 2.25,
                "market_eb_hurdles": prod_cfgs[tn][7],
            }
            for tn in prod_cfgs
        }
        prod_exit_cfg = prod_cfgs["hft_active"][6]
        oos_sum = {
            "hft_active_edgepro_2x": student_res["hft_active"]["wave9_full_dual_loop"],
            "active_swing_edgepro_2x": student_res["active_swing"]["wave9_full_dual_loop"],
            "hft_active_teacher9m_2x": teacher_res["hft_active"]["wave9_full_dual_loop"],
        }
        export_info = export_wave9_artifacts(prod_teacher, prod_student, prod_exit_net, prod_exit_cfg, op_json, oos_sum)
        print(f"\nExported Wave 9 XL Teacher (9M) + Pure-Rust EdgePro (1M) + Open Formats: {export_info}", flush=True)

    report = {
        "wave": "Wave 9 XL — ~8.8M-Param MacroMoETransformer (RoPE + SwiGLU MoE + QR-DQN + MFE/MAE + 45-Market Daily Macro) + ~1.05M-Param Pure-Rust EdgePro Student",
        "built_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "device": str(DEVICE),
        "elapsed_s": round(time.time() - t0, 1),
        "markets": sorted(panels.keys()),
        "risk_profile": f"SL={SL_MULT}*ATR14, Initial TP={TP_MULT}*ATR14 (2.00:1), Runner TP=3.50-3.60R, Horizon={HORIZON_BARS} H1 bars",
        "teacher_9m_ensemble": teacher_res,
        "rust_edge_pro_1m": student_res,
        "exported_artifacts": export_info,
    }
    rep_path = OUT_DIR / "wave9_nexus_v11_xl_report.json"
    rep_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"Saved Wave 9 XL report -> {rep_path} (total elapsed={report['elapsed_s']}s)", flush=True)


if __name__ == "__main__":
    run_wave9()
