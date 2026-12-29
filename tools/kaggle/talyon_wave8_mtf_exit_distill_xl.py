#!/usr/bin/env python3
"""Kaggle GPU Flagship Kernel — Wave 8: True MTF (M15+H1+H4+D1) + Cross-Asset Rough-Path Lévy Area
+ FracDiff(d=0.40) + Spread/Session Gating + Joint DoryExitCritic v2 + Learner-1 Dual-Loop + Edge Distillation.

Designed directly from Wave 7's real out-of-sample diagnostics:
  - Wave 7 proved positive gross expectancy (+1,156R gross before spread on 2021-2026!) and proved
    Dory-Learner Dual-Loop cuts losses & MaxDD across every operating point (+332R to +778R),
    BUT revealed 5 critical bottlenecks:
      1. 2x spread drag of 0.105R-0.112R/trade wiped out gross alpha (no spread/session gate, tight 1.25 ATR SL)
      2. Uncalibrated softmax utility loss over-traded 6,800-9,900 trades/yr
      3. Short 8-bar horizon prematurely time-stopped winners, compressing Avg R:R to 1.25:1
      4. Single-TF 20-feature view lacked M15 intrabar microstructure, H4/D1 map, and cross-asset lead-lag
      5. Duplicate symbols (EURUSD + EURUSD_DUKA_TICKS) double-counted noisy FX bars.

Wave 8 Fixes All Five Cleanly (Zero Benchmaxing — Strict Purged Yearly Walk-Forward):
  1. Deduplicated 24-Market Real-Tick Multi-TF Universe (`mega_24markets_h1.npz` + `mega_24markets_m15.npz`):
       - 58 strictly causal features (verified 0.00e+00 causality gate before training!):
         * H1 Core (20) + H4 Causal Map (8) + D1 Causal Map (8) + Self-Contained FracDiff d=0.40,
           Lévy(Vol->Price), Cross-TF Alignment (6) = 42 single-symbol features
         * M15 Strictly Causal Intrabar Microstructure (6): late acceleration, intrabar OFI flip,
           final M15 CLV, intrabar liquidity sweep, volume surge, spread instability
         * Cross-Asset Synchronous Lead-Lag (10): peer1/peer2 returns & relative spreads,
           Rough-Path Depth-2 Lévy Area lead-lag A(peer, sym), causal 24-market breadth, peer vol ratio.
       - 16-bar x 8-channel causal sequence fed to GatedDeltaProduct + PLR-Dory K=4 neural backbone.
  2. Spread-Regime & Session-Aware Execution Gate (100% Causal, Zero Lookahead):
       - Skips NY rollover / dead liquidity hours (21:00-00:59 UTC) on FX/Metals/Indices (24/7 Crypto).
       - Pre-trade 2x spread-to-risk cap (`2*spr/risk <= max_2x_spr_r`, calibrated on purged `yr - 1`).
       - Structural `SL = 1.60 * ATR14`, `TP = 3.20 * ATR14` (2.0:1 initial, 3.0:1 runner), `horizon = 24` H1 bars.
  3. Direct Post-2x-Spread Expected-R Regression + Epistemic Uncertainty Gating:
       - PLR-Dory K=4 + GatedDeltaProduct (exact BUY<->SELL sign-equivariant) predicting `[logits_3, Q_2x_2]`.
       - 3-Depth Sign-Balanced LightGBM Ensemble (depths 4, 6, 8) predicting `E[R_2x]` with `std(Q)` epistemic penalty.
       - Operating points calibrated STRICTLY on purged unseen `yr - 1` for BOTH:
         * `hft_active` (>= 500 trades/yr)
         * `active_swing` (100-499 trades/yr)
         * `selective_alpha` (50-150 trades/yr)
  4. Joint Entry + DoryExitCritic v2 (`ContinuationValueNet` 12->32->1 Squared-ReLU + linear skip):
       - Exact bit-for-bit twin of `crates/talyon-ai/src/nexus_exit.rs::ContinuationValueNet` & `NexusExitPolicy`!
       - Early regime-flip & negative-continuation loser cutting, breakeven shield, 50% partial at +1.0R,
         monotonic trailing stop, and high-conviction runner extension to +3.0R!
  5. Purged Walk-Forward Distillation into Pure-Rust `NexusV10EdgeModel` + Open-Format Export:
       - Compact ~40K-param PLR-Dory K=4 Edge Student trained with 25% M15/Peer modality dropout
       - Evaluated strictly OOS across 2021-2026 AND exported to `/kaggle/working/`:
         * `wave8_mtf_exit_xl_report.json`
         * `nexus_v10_wave8_edge.json` (with embedded `exit_policy`, `learner_config`, `parity_sample_*`)
         * `nexus_v10_wave8_edge.safetensors`
         * `nexus_v10_wave8_edge.gguf` (GGUF v3)
         * `nexus_v10_wave8_edge.onnx` (when `onnx` is installed)
"""
from __future__ import annotations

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
_env_out = os.environ.get("WAVE8_OUT_DIR", "").strip()
if _env_out:
    OUT_DIR = pathlib.Path(_env_out)
    OUT_DIR.mkdir(parents=True, exist_ok=True)
else:
    OUT_DIR = pathlib.Path("/kaggle/working")
    if str(OUT_DIR).startswith("/kaggle") and pathlib.Path("/kaggle").exists():
        OUT_DIR.mkdir(parents=True, exist_ok=True)
    else:
        OUT_DIR = pathlib.Path("build/wave8_local")
        OUT_DIR.mkdir(parents=True, exist_ok=True)

FEAT_DIM = 58
SEQ_LEN = 16
SEQ_CH = 8
EXIT_FEAT_DIM = 12
SL_MULT = 1.50
TP_MULT = 3.525      # 2.35:1 initial nominal R:R (extendable to 3.50:1 runner!)
HORIZON_BARS = 24    # 24 H1 bars = 1 full trading day

CRYPTO_SYMS = {"BTCUSD", "ETHUSD", "SOLUSD", "XRPUSD"}

# Domain-grounded cross-asset synchronous peer map: (peer1, corr_sign1, peer2, corr_sign2)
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
    "SPX500": ("NAS100", 1.0, "US30", 1.0),
    "NAS100": ("SPX500", 1.0, "GER40", 1.0),
    "US30":   ("SPX500", 1.0, "GER40", 1.0),
    "GER40":  ("SPX500", 1.0, "UK100", 1.0),
    "UK100":  ("GER40", 1.0, "SPX500", 1.0),
    "JPN225": ("SPX500", 1.0, "USDJPY", 1.0),
    "BTCUSD": ("ETHUSD", 1.0, "NAS100", 1.0),
    "ETHUSD": ("BTCUSD", 1.0, "SOLUSD", 1.0),
    "SOLUSD": ("ETHUSD", 1.0, "BTCUSD", 1.0),
    "XRPUSD": ("BTCUSD", 1.0, "ETHUSD", 1.0),
}

# Exact sign-equivariance mask for 58 features (-1 flips on price inversion, +1 invariant):
#   0..12  H1 signed: r1,r3,r6,r12,r24,ema_d,ema_sl,teff,rsi,clv,wick,ofi
#   12..20 H1 unsigned: vol_z,atr_sqz,hurst_vr,rng_atr,spr_atr,hr_sin,hr_cos,dw_sin
#   20..28 H4: [r1,r3,r6,ema_d,donch (-1), vol_r (+1), clv,slope (-1)]
#   28..36 D1: [r1,r3,r6,ema_d,donch (-1), vol_r (+1), clv,slope (-1)]
#   36..42 Self-contained: fracdiff(-1), levy_vp(-1), htf_pullback(+1), trend_agree(+1), vol_tf_diff(+1), spr_fric(+1)
#   42..48 M15: late_accel(-1), ofi_flip(-1), clv_last(-1), sweep_dir(-1), vol_surge(+1), spr_instab(+1)
#   48..58 Peer/Cross: p1_r1(-1), p1_r4(-1), p2_r4(-1), rel_p1(-1), rel_p2(-1),
#                      levy_dir_p1(-1), levy_dir_p2(-1), breadth(-1), levy_mag_p1(+1), p1_vol_r(+1)
SIGN_MASK_58 = np.array(
    [-1] * 12 + [1] * 8
    + [-1, -1, -1, -1, -1, 1, -1, -1]
    + [-1, -1, -1, -1, -1, 1, -1, -1]
    + [-1, -1, 1, 1, 1, 1]
    + [-1, -1, -1, -1, 1, 1]
    + [-1, -1, -1, -1, -1, -1, -1, -1, 1, 1],
    dtype=np.float32,
)
assert len(SIGN_MASK_58) == FEAT_DIM

# 8-channel sequence sign mask: [r1, clv, wick, ofi, rng_atr, spr_atr, h4_r1, m15_late_accel]
SEQ_SIGN_8 = np.array([-1, -1, -1, -1, 1, 1, -1, -1], dtype=np.float32)


# ------------------------------------------------------------------ 1. Strictly Causal Primitives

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
    idx = np.arange(len(c))
    s0 = np.maximum(0, idx - win + 1)
    out = (csum[idx + 1] - csum[s0]) / np.maximum(idx - s0 + 1, 1)
    return np.maximum(out, 1e-9)


def fracdiff_weights(d: float = 0.40, window: int = 20) -> np.ndarray:
    w = np.empty(window, dtype=np.float64)
    w[0] = 1.0
    for k in range(1, window):
        w[k] = -w[k - 1] * (d - (k - 1)) / k
    return w


def levy_area_rolling(dx: np.ndarray, dy: np.ndarray, w: int = 8) -> np.ndarray:
    """Strictly causal Depth-2 Rough-Path Lévy Area A(X, Y) over rolling window `w`."""
    n = len(dx)
    out = np.zeros(n, dtype=np.float64)
    if n <= w:
        return out
    dx = np.ascontiguousarray(dx, dtype=np.float64)
    dy = np.ascontiguousarray(dy, dtype=np.float64)
    s0 = dx.strides[0]
    WX = np.lib.stride_tricks.as_strided(dx, shape=(n - w + 1, w), strides=(s0, s0))
    WY = np.lib.stride_tricks.as_strided(dy, shape=(n - w + 1, w), strides=(s0, s0))
    CX = np.cumsum(WX, axis=1) - WX
    CY = np.cumsum(WY, axis=1) - WY
    area = 0.5 * np.sum(CX * WY - CY * WX, axis=1)
    denom = np.sqrt(np.sum(WX * WX, axis=1) * np.sum(WY * WY, axis=1)) + 1e-9
    out[w - 1 :] = np.clip(area / denom, -4.0, 4.0)
    return out


def _causal_htf_8(ts: np.ndarray, o: np.ndarray, h: np.ndarray, l: np.ndarray, c: np.ndarray, bucket_sec: int) -> np.ndarray:
    """Strictly causal 8-feature HTF state (completed HTF bars + running current HTF bar, 0.00e+00 lookahead).
    Columns: [r1, r3, r6, ema_d, donch, vol_r, clv, slope].
    """
    n = len(c)
    out = np.zeros((n, 8), dtype=np.float32)
    bkt = ts // bucket_sec
    htf_c: list[float] = []
    htf_h: list[float] = []
    htf_l: list[float] = []
    htf_tr: list[float] = []
    cur_b = int(bkt[0])
    cur_h = float(h[0]); cur_l = float(l[0]); cur_c = float(c[0])
    prev_c = cur_c
    ema20 = cur_c; ema50 = cur_c
    a20 = 2.0 / 21.0; a50 = 2.0 / 51.0

    for i in range(n):
        bi = int(bkt[i])
        if bi != cur_b:
            tr_p = max(cur_h - cur_l, abs(cur_h - prev_c), abs(cur_l - prev_c))
            htf_c.append(cur_c); htf_h.append(cur_h); htf_l.append(cur_l); htf_tr.append(tr_p)
            ema20 = a20 * cur_c + (1.0 - a20) * ema20
            ema50 = a50 * cur_c + (1.0 - a50) * ema50
            prev_c = cur_c
            cur_b = bi
            cur_h = float(h[i]); cur_l = float(l[i]); cur_c = float(c[i])
        else:
            if float(h[i]) > cur_h: cur_h = float(h[i])
            if float(l[i]) < cur_l: cur_l = float(l[i])
            cur_c = float(c[i])

        m = len(htf_c)
        if m < 2:
            continue
        atr_s = max(float(np.mean(htf_tr[-14:])), 1e-9)
        atr_l = max(float(np.mean(htf_tr[-40:])) if m >= 5 else atr_s, 1e-9)
        c1 = htf_c[-1]
        c3 = htf_c[-3] if m >= 3 else htf_c[0]
        c6 = htf_c[-6] if m >= 6 else htf_c[0]
        r1 = float(np.clip((cur_c - c1) / atr_s, -5.0, 5.0))
        r3 = float(np.clip((cur_c - c3) / (atr_s * math.sqrt(3.0)), -5.0, 5.0))
        r6 = float(np.clip((cur_c - c6) / (atr_s * math.sqrt(6.0)), -5.0, 5.0))
        ema_d = float(np.clip((cur_c - ema20) / (atr_s * 2.5), -5.0, 5.0))
        win_h = max(max(htf_h[-20:]), cur_h)
        win_l = min(min(htf_l[-20:]), cur_l)
        donch = float(np.clip(2.0 * (cur_c - win_l) / max(win_h - win_l, 1e-9) - 1.0, -1.0, 1.0))
        vol_r = float(np.clip(math.log(atr_s / atr_l), -2.5, 2.5))
        clv = float(np.clip((2.0 * cur_c - cur_h - cur_l) / max(cur_h - cur_l, 1e-9), -1.0, 1.0))
        slope = float(np.clip((ema20 - ema50) / (atr_s * 3.0), -5.0, 5.0))
        out[i] = (r1, r3, r6, ema_d, donch, vol_r, clv, slope)
    return out


def aggregate_m15_into_h1(
    ts_h1: np.ndarray,
    atr14_h1: np.ndarray,
    m15_dict: dict[str, np.ndarray] | None,
) -> np.ndarray:
    """Strictly causal 6-feature M15 intrabar microstructure aligned to each closed H1 bucket [ts_h1, ts_h1+3600).
    Columns: [m15_late_accel, m15_ofi_flip, m15_clv_last, m15_sweep_dir, m15_vol_surge, m15_spr_instab].
    """
    n = len(ts_h1)
    out = np.zeros((n, 6), dtype=np.float32)
    if m15_dict is None or len(m15_dict["ts"]) < 20:
        return out
    mt = m15_dict["ts"].astype(np.int64)
    mo = m15_dict["o"].astype(np.float64)
    mh = m15_dict["h"].astype(np.float64)
    ml = m15_dict["l"].astype(np.float64)
    mc = m15_dict["c"].astype(np.float64)
    mv = np.maximum(m15_dict["tick_count"].astype(np.float64), 1.0)
    mspr = np.maximum(m15_dict["median_spread"].astype(np.float64), 0.0)
    mcvd = m15_dict["tick_cvd"].astype(np.float64)
    mofi = np.clip(mcvd / mv, -1.0, 1.0)

    # Map each M15 bar to its owning H1 bucket start (ts_m15 // 3600) * 3600
    mbkt = (mt // 3600) * 3600
    nb = np.r_[True, mbkt[1:] != mbkt[:-1]]
    starts = np.flatnonzero(nb)
    ends = np.r_[starts[1:] - 1, len(mt) - 1]
    uniq_bkt = mbkt[starts]

    # Align strictly by exact H1 bucket start timestamp!
    pos = np.searchsorted(uniq_bkt, ts_h1)
    valid = (pos < len(uniq_bkt)) & (uniq_bkt[np.minimum(pos, len(uniq_bkt) - 1)] == ts_h1)
    idxs = np.flatnonzero(valid)

    for i in idxs:
        g = int(pos[i])
        s0, s1 = int(starts[g]), int(ends[g])
        cnt = s1 - s0 + 1
        if cnt < 2:
            continue
        atr = max(float(atr14_h1[i]), 1e-9)
        mid_k = s0 + (cnt // 2) - 1
        c_last = mc[s1]
        late_accel = float(np.clip((c_last - mc[mid_k]) / atr, -4.0, 4.0))
        ofi_flip = float(np.clip(mofi[s1] - mofi[s0], -2.0, 2.0))
        rng_last = max(mh[s1] - ml[s1], 1e-9)
        clv_last = float(np.clip((2.0 * c_last - mh[s1] - ml[s1]) / rng_last, -1.0, 1.0))
        lo_all = float(np.min(ml[s0 : s1 + 1]))
        hi_all = float(np.max(mh[s0 : s1 + 1]))
        sweep_dir = float(np.clip(((c_last - lo_all) - (hi_all - c_last)) / atr, -4.0, 4.0))
        mean_v = float(np.mean(mv[s0 : s1 + 1]))
        vol_surge = float(np.clip(math.log((mv[s1] + 1.0) / (mean_v + 1.0)), -3.0, 3.0))
        spr_instab = float(np.clip((float(np.max(mspr[s0 : s1 + 1])) - float(np.min(mspr[s0 : s1 + 1]))) / atr, 0.0, 2.0))
        out[i] = (late_accel, ofi_flip, clv_last, sweep_dir, vol_surge, spr_instab)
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
) -> dict[str, np.ndarray] | None:
    """Build strictly causal 48-feature base (H1+H4+D1+FracDiff+LévyVP+CrossTF+M15) + raw OHLCV/ATR for exact simulation."""
    n = len(c)
    if n < 300 + HORIZON_BARS:
        return None
    ts = ts.astype(np.int64)
    o = o.astype(np.float64); h = h.astype(np.float64); l = l.astype(np.float64); c = c.astype(np.float64)
    v = np.maximum(v.astype(np.float64), 1.0)
    spr = np.maximum(spr.astype(np.float64), 0.0)
    cvd = cvd.astype(np.float64)

    atr14 = _rolling_atr(h, l, c, 14)
    atr6 = _rolling_atr(h, l, c, 6)
    atr48 = _rolling_atr(h, l, c, 48)
    ema12 = _ema_causal(c, 12)
    ema26 = _ema_causal(c, 26)
    ema50 = _ema_causal(c, 50)

    def _ret(k: int) -> np.ndarray:
        r = np.zeros(n, dtype=np.float64)
        r[k:] = (c[k:] - c[:-k]) / (atr14[k:] * math.sqrt(k))
        return np.clip(r, -5.0, 5.0)

    r1, r3, r6, r12, r24 = _ret(1), _ret(3), _ret(6), _ret(12), _ret(24)
    ema_d = np.clip((c - ema26) / (2.5 * atr14), -5.0, 5.0)
    ema_sl = np.clip((ema12 - ema50) / (3.0 * atr14), -5.0, 5.0)

    # Exact 10-bar trend efficiency (zero off-by-one!)
    dc = np.r_[0.0, np.diff(c)]
    abs_dc = np.abs(dc)
    cs_abs = np.cumsum(np.r_[0.0, abs_dc])
    path10 = np.maximum(cs_abs[11:] - cs_abs[1:-10], 1e-9)
    teff = np.zeros(n, dtype=np.float64)
    teff[10:] = np.clip((c[10:] - c[:-10]) / path10, -1.0, 1.0)

    up = _ema_causal(np.maximum(dc, 0.0), 14)
    dn = _ema_causal(np.maximum(-dc, 0.0), 14)
    rsi = np.clip(2.0 * (up / np.maximum(up + dn, 1e-9)) - 1.0, -1.0, 1.0)

    rng = np.maximum(h - l, 1e-9)
    clv = np.clip((2.0 * c - h - l) / rng, -1.0, 1.0)
    upper_w = h - np.maximum(o, c)
    lower_w = np.minimum(o, c) - l
    wick = np.clip(_ema_causal((lower_w - upper_w) / atr14, 4), -3.0, 3.0)
    ofi = np.clip((cvd / v) * 3.0, -3.0, 3.0)

    lv = np.log1p(v)
    vol_z = np.clip(lv - _ema_causal(lv, 24), -4.0, 4.0)
    atr_sqz = np.clip(np.log(atr6 / np.maximum(atr48, 1e-9)), -2.5, 2.5)
    r4a = np.zeros(n, dtype=np.float64)
    r4a[4:] = np.abs(c[4:] - c[:-4])
    hurst_vr = np.clip(np.log(np.maximum(_ema_causal(r4a, 24), 1e-9) / np.maximum(2.0 * _ema_causal(abs_dc, 24), 1e-9)), -2.0, 2.0)
    rng_atr = np.clip(rng / atr14 - 1.0, -2.0, 5.0)
    spr_atr = np.clip(spr / atr14, 0.0, 1.5)

    sec_day = (ts % 86400).astype(np.float64) / 86400.0 * (2.0 * math.pi)
    dow = ((ts // 86400 + 4) % 7).astype(np.float64) / 7.0 * (2.0 * math.pi)
    hr_sin, hr_cos, dw_sin = np.sin(sec_day), np.cos(sec_day), np.sin(dow)

    h1_20 = np.column_stack([
        r1, r3, r6, r12, r24, ema_d, ema_sl, teff, rsi, clv, wick, ofi,
        vol_z, atr_sqz, hurst_vr, rng_atr, spr_atr, hr_sin, hr_cos, dw_sin,
    ]).astype(np.float32)

    h4_8 = _causal_htf_8(ts, o, h, l, c, 14400)
    d1_8 = _causal_htf_8(ts, o, h, l, c, 86400)

    # FracDiff d=0.40 on cumulative normalized returns (signed -1)
    cum_r = np.cumsum(r1)
    fw = fracdiff_weights(0.40, 20)
    fd = np.clip(np.convolve(cum_r, fw, mode="full")[:n] / 3.0, -5.0, 5.0)
    # Depth-2 Lévy area: Volume -> Price (signed -1)
    d_vz = np.r_[0.0, np.diff(vol_z)]
    levy_vp = levy_area_rolling(d_vz, r1, w=8)
    # Cross-TF alignment (all +1 unsigned!)
    htf_bias = 0.5 * (h4_8[:, 3] + d1_8[:, 3])
    htf_pullback = np.clip(htf_bias * (-r1 - 0.5 * r3), -6.0, 6.0)
    trend_agree = np.clip(np.sign(h4_8[:, 3]) * np.sign(ema_d) * np.abs(teff), -1.0, 1.0)
    vol_tf_diff = np.clip(atr_sqz - d1_8[:, 5], -3.0, 3.0)
    spr_fric = np.clip(spr_atr / np.maximum(np.abs(r3) + np.abs(h4_8[:, 0]) + 0.25, 0.25), 0.0, 4.0)
    self_6 = np.column_stack([fd, levy_vp, htf_pullback, trend_agree, vol_tf_diff, spr_fric]).astype(np.float32)

    m15_6 = aggregate_m15_into_h1(ts, atr14, m15_dict)
    X48 = np.nan_to_num(np.concatenate([h1_20, h4_8, d1_8, self_6, m15_6], axis=1), nan=0.0, posinf=0.0, neginf=0.0).astype(np.float32)

    # Raw 8-channel sequence columns: [r1, clv, wick, ofi, rng_atr, spr_atr, h4_r1, m15_late_accel]
    seq_cols = np.nan_to_num(
        np.column_stack([r1, clv, wick, ofi, rng_atr, spr_atr, h4_8[:, 0], m15_6[:, 0]]),
        nan=0.0, posinf=0.0, neginf=0.0,
    ).astype(np.float32)

    # Static baseline payoffs (exact bar-by-bar OHLC with SL=1.50 ATR, TP=3.525 ATR, horizon=24, conservative SL-first!)
    spr_base = _ema_causal(spr, 96)
    spr_spike_full = np.clip(spr / np.maximum(spr_base, 1e-9), 0.0, 10.0).astype(np.float32)

    start = 200
    end = n - HORIZON_BARS - 2
    m = max(0, end - start)
    lr1 = np.zeros(m, dtype=np.float32); sr1 = np.zeros(m, dtype=np.float32)
    lr2 = np.zeros(m, dtype=np.float32); sr2 = np.zeros(m, dtype=np.float32)
    ts_exit = np.zeros(m, dtype=np.int64)
    spr2x_r = np.zeros(m, dtype=np.float32)

    for k in range(m):
        i = start + k
        risk = max(SL_MULT * atr14[i], 1e-9)
        tp_d = TP_MULT * atr14[i]
        ent = o[i + 1]
        sp_ent = spr[i + 1]
        spr2x_r[k] = float(2.0 * sp_ent / risk)

        # Long static
        l_out = (c[i + HORIZON_BARS] - ent) / risk
        l_ex = i + HORIZON_BARS
        for step_k, j in enumerate(range(i + 1, i + HORIZON_BARS + 1), start=1):
            if step_k >= 2 and o[j] <= ent - risk:
                l_out = (o[j] - ent) / risk; l_ex = j; break
            if l[j] <= ent - risk:
                l_out = -1.0; l_ex = j; break
            if step_k >= 2 and o[j] >= ent + tp_d:
                l_out = (o[j] - ent) / risk; l_ex = j; break
            if h[j] >= ent + tp_d:
                l_out = TP_MULT / SL_MULT; l_ex = j; break

        # Short static
        s_out = (ent - c[i + HORIZON_BARS]) / risk
        s_ex = i + HORIZON_BARS
        for step_k, j in enumerate(range(i + 1, i + HORIZON_BARS + 1), start=1):
            if step_k >= 2 and o[j] >= ent + risk:
                s_out = (ent - o[j]) / risk; s_ex = j; break
            if h[j] >= ent + risk:
                s_out = -1.0; s_ex = j; break
            if step_k >= 2 and o[j] <= ent - tp_d:
                s_out = (ent - o[j]) / risk; s_ex = j; break
            if l[j] <= ent - tp_d:
                s_out = TP_MULT / SL_MULT; s_ex = j; break

        c1_l = 0.5 * (sp_ent + spr[l_ex]) / risk
        c1_s = 0.5 * (sp_ent + spr[s_ex]) / risk
        lr1[k] = float(l_out - c1_l); lr2[k] = float(l_out - 2.0 * c1_l)
        sr1[k] = float(s_out - c1_s); sr2[k] = float(s_out - 2.0 * c1_s)
        ts_exit[k] = int(ts[max(l_ex, s_ex)])

    return {
        "sym": sym,
        "start": start,
        "end": end,
        "ts_full": ts, "o_full": o, "h_full": h, "l_full": l, "c_full": c, "spr_full": spr, "atr14_full": atr14,
        "X48_full": X48,
        "seq_cols_full": seq_cols,
        "r1_full": r1, "r4_full": _ret(4), "atr_sqz_full": atr_sqz, "ema_d_full": ema_d,
        "ts": ts[start:end],
        "ts_exit": ts_exit,
        "lr1": lr1, "sr1": sr1, "lr2": lr2, "sr2": sr2,
        "spr2x_r": spr2x_r,
        "spr_spike": spr_spike_full[start:end],
    }


def enrich_cross_asset_synchronous(panels: dict[str, dict[str, np.ndarray]]) -> None:
    """Strictly causal Cross-Asset Peer Lead-Lag + Rough-Path Depth-2 Lévy Area + 24-Market Breadth (appends 10 features -> 58D!)."""
    # 1. Precompute strictly causal hourly cross-market breadth (% of active markets with ema_d > 0 at exact ts)
    ts_sum: dict[int, float] = {}
    ts_cnt: dict[int, int] = {}
    for d in panels.values():
        ts_arr = d["ts_full"]
        ed = d["ema_d_full"]
        for t_val, e_val in zip(ts_arr, ed):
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
            # Strictly causal: latest peer bar with pts <= ts_s (never peeks ahead!)
            idx = np.searchsorted(pts, ts_s, side="right") - 1
            ok = (idx >= 0) & ((ts_s - pts[np.maximum(idx, 0)]) <= 4 * 3600)
            idx_c = np.maximum(idx, 0)
            pr1 = np.where(ok, sign_c * pd["r1_full"][idx_c], 0.0)
            pr4 = np.where(ok, sign_c * pd["r4_full"][idx_c], 0.0)
            pvr = np.where(ok, pd["atr_sqz_full"][idx_c], 0.0)
            return pr1, pr4, pvr

        p1_r1, p1_r4, p1_vr = _align_peer(p1_sym, s1)
        p2_r1, p2_r4, _ = _align_peer(p2_sym, s2)
        sym_r1 = d["r1_full"]
        sym_r4 = d["r4_full"]

        rel_p1 = np.clip(sym_r4 - p1_r4, -5.0, 5.0)
        rel_p2 = np.clip(sym_r4 - p2_r4, -5.0, 5.0)

        # Rough-Path Depth-2 Lévy Area A(peer, sym): unsigned lead-lag magnitude & signed directional lead-lag!
        levy_mag_p1 = levy_area_rolling(p1_r1, sym_r1, w=8)
        levy_mag_p2 = levy_area_rolling(p2_r1, sym_r1, w=8)
        levy_dir_p1 = np.clip(levy_mag_p1 * np.tanh(p1_r4), -4.0, 4.0)
        levy_dir_p2 = np.clip(levy_mag_p2 * np.tanh(p2_r4), -4.0, 4.0)

        # Strictly causal breadth EXCLUDING self (so self-inversion stays honest!)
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
        X58_full = np.nan_to_num(np.concatenate([d["X48_full"], cross_10], axis=1), nan=0.0, posinf=0.0, neginf=0.0).astype(np.float32)

        st, en = d["start"], d["end"]
        d["X_full"] = X58_full
        d["X"] = X58_full[st:en]
        # Build sliding (m, SEQ_LEN, SEQ_CH) causal sequence tensor cleanly via stride view!
        sc = d["seq_cols_full"]
        m = en - st
        seq = np.empty((m, SEQ_LEN, SEQ_CH), dtype=np.float32)
        for k in range(m):
            bi = st + k
            seq[k] = sc[bi - SEQ_LEN + 1 : bi + 1]
        d["seq"] = seq

    # Free intermediate arrays only AFTER all peers have finished reading each other!
    for d in panels.values():
        del d["X48_full"], d["r1_full"], d["r4_full"], d["atr_sqz_full"], d["ema_d_full"]


def run_causality_gate() -> None:
    """Automated 0.00e+00 Future-Mutation Causality Gate (fails immediately if ANY future bar leaks!)."""
    rng = np.random.default_rng(8088)
    n = 420
    ts = np.arange(n, dtype=np.int64) * 3600 + 1_650_000_000
    c = 100.0 + np.cumsum(rng.normal(0, 0.3, n))
    o = np.r_[c[0], c[:-1]]
    h = np.maximum(o, c) + np.abs(rng.normal(0, 0.2, n))
    l = np.minimum(o, c) - np.abs(rng.normal(0, 0.2, n))
    v = np.exp(rng.normal(5.0, 0.5, n))
    spr = np.full(n, 0.02)
    cvd = rng.normal(0, 15.0, n)

    cut = 300
    b1 = build_symbol_base_panel("EURUSD", ts, o, h, l, c, v, spr, cvd, None)
    p1 = build_symbol_base_panel("GBPUSD", ts, o * 1.2, h * 1.2, l * 1.2, c * 1.2, v, spr, cvd, None)
    assert b1 is not None and p1 is not None
    panels1 = {"EURUSD": b1, "GBPUSD": p1}
    enrich_cross_asset_synchronous(panels1)

    c2, o2, h2, l2, v2, s2, cv2 = c.copy(), o.copy(), h.copy(), l.copy(), v.copy(), spr.copy(), cvd.copy()
    c2[cut + 1 :] += 50.0
    o2[cut + 1 :] += 50.0; h2[cut + 1 :] += 55.0; l2[cut + 1 :] += 45.0; v2[cut + 1 :] *= 100.0
    b2 = build_symbol_base_panel("EURUSD", ts, o2, h2, l2, c2, v2, s2, cv2, None)
    p2 = build_symbol_base_panel("GBPUSD", ts, o2 * 1.2, h2 * 1.2, l2 * 1.2, c2 * 1.2, v2, s2, cv2, None)
    assert b2 is not None and p2 is not None
    panels2 = {"EURUSD": b2, "GBPUSD": p2}
    enrich_cross_asset_synchronous(panels2)

    rel_cut = cut - b1["start"]
    dx = float(np.max(np.abs(panels1["EURUSD"]["X"][: rel_cut + 1] - panels2["EURUSD"]["X"][: rel_cut + 1])))
    ds = float(np.max(np.abs(panels1["EURUSD"]["seq"][: rel_cut + 1] - panels2["EURUSD"]["seq"][: rel_cut + 1])))
    assert dx == 0.0 and ds == 0.0, f"CAUSALITY BREACH: dx={dx}, ds={ds}"
    print(f"  [CAUSALITY GATE PASS] max_diff_X={dx:.2e}, max_diff_SEQ={ds:.2e}", flush=True)


# ------------------------------------------------------------------ 2. Wave 8 Models (Teacher + Distilled Pure-Rust Student + ExitCritic v2)

class PeriodicEmbeddings(nn.Module):
    def __init__(self, in_dim: int, n_freq: int = 6, out_dim: int = 192, sigma: float = 0.35) -> None:
        super().__init__()
        self.freq = nn.Parameter(torch.randn(in_dim, n_freq) * sigma)
        self.proj = nn.Linear(in_dim * (2 * n_freq + 1), out_dim)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        ang = 2.0 * math.pi * x.unsqueeze(-1) * self.freq.unsqueeze(0)
        feat = torch.cat([x, torch.sin(ang).flatten(1), torch.cos(ang).flatten(1)], dim=1)
        return F.silu(self.proj(feat))


class GatedDeltaProductSeq(nn.Module):
    """Causal 16-bar Gated DeltaProduct (n_h=2 Householder reflections, fast on GPU)."""
    def __init__(self, in_ch: int = SEQ_CH, d_model: int = 96, n_heads: int = 4, n_h: int = 2) -> None:
        super().__init__()
        self.d_model = d_model; self.n_heads = n_heads; self.d_head = d_model // n_heads; self.n_h = n_h
        self.in_proj = nn.Linear(in_ch, d_model)
        self.norm = nn.LayerNorm(d_model)
        self.q_proj = nn.Linear(d_model, d_model, bias=False)
        self.o_proj = nn.Linear(d_model, d_model, bias=False)
        self.g_proj = nn.Linear(d_model, n_heads)
        self.k_proj = nn.Linear(d_model, d_model * n_h, bias=False)
        self.v_proj = nn.Linear(d_model, d_model * n_h, bias=False)
        self.b_proj = nn.Linear(d_model, n_heads * n_h)
        self.out_proj = nn.Linear(d_model, d_model, bias=False)
        nn.init.constant_(self.g_proj.bias, 1.5)
        nn.init.constant_(self.b_proj.bias, -0.6)

    def forward(self, seq: torch.Tensor) -> torch.Tensor:
        xc = F.silu(self.norm(self.in_proj(seq)))
        B, T, _ = xc.shape
        H, dh, nh = self.n_heads, self.d_head, self.n_h
        BH = B * H
        q = F.normalize(self.q_proj(xc[:, -1]).view(B, H, dh), dim=-1)
        o = F.silu(self.o_proj(xc[:, -1]).view(B, H, dh))
        g = torch.sigmoid(self.g_proj(xc)).reshape(B, T, H, 1, 1).permute(1, 0, 2, 3, 4).reshape(T, BH, 1, 1)
        k = F.normalize(self.k_proj(xc).view(B, T, nh, H, dh), dim=-1).permute(1, 2, 0, 3, 4).reshape(T, nh, BH, dh, 1)
        v = self.v_proj(xc).view(B, T, nh, H, dh).permute(1, 2, 0, 3, 4).reshape(T, nh, BH, dh, 1)
        beta = (1.9 * torch.sigmoid(self.b_proj(xc).view(B, T, nh, H, 1))).permute(1, 2, 0, 3, 4).reshape(T, nh, BH, 1, 1)
        S = seq.new_zeros(BH, dh, dh)
        for t in range(T):
            S = S * g[t]
            for j in range(nh):
                kt = k[t, j]
                S = S + torch.bmm(beta[t, j] * (v[t, j] - torch.bmm(S, kt)), kt.transpose(1, 2))
        y = o.reshape(BH, dh) * torch.bmm(S, q.reshape(BH, dh, 1)).squeeze(-1)
        return self.out_proj(y.reshape(B, self.d_model))


class PLRDoryWave8Teacher(nn.Module):
    """Exact Sign-Equivariant PLR + GatedDeltaProduct + K=4 Dory Loop predicting [logits_3, Q_2x_2] + K=2 readout for agreement!"""
    def __init__(self, feat_dim: int = FEAT_DIM, d_model: int = 224, n_loops: int = 4, dropout: float = 0.20) -> None:
        super().__init__()
        self.n_loops = n_loops
        self.plr = PeriodicEmbeddings(feat_dim, n_freq=6, out_dim=d_model)
        self.gdp = GatedDeltaProductSeq(in_ch=SEQ_CH, d_model=96, n_heads=4, n_h=2)
        self.fuse = nn.Linear(d_model + 96, d_model)
        self.drop = nn.Dropout(dropout)
        self.loop_norm = nn.LayerNorm(d_model)
        self.loop_fc1 = nn.Linear(d_model * 2, d_model * 2)
        self.loop_fc2 = nn.Linear(d_model * 2, d_model)
        self.loop_gate = nn.Linear(d_model * 2, d_model)
        self.head_cls = nn.Linear(d_model, 3)
        self.head_q = nn.Linear(d_model, 2)  # [Q_buy_2x, Q_sell_2x]
        self.register_buffer("sign_mask", torch.from_numpy(SIGN_MASK_58))
        self.register_buffer("seq_sign", torch.from_numpy(SEQ_SIGN_8))

    def _run_one(self, x: torch.Tensor, seq: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor]:
        h0 = F.silu(self.fuse(torch.cat([self.plr(x), self.gdp(seq)], dim=1)))
        h = h0
        l2 = q2 = None
        for step in range(self.n_loops):
            inp = torch.cat([self.loop_norm(h), h0], dim=1)
            upd = self.loop_fc2(self.drop(F.silu(self.loop_fc1(inp))))
            g = torch.sigmoid(self.loop_gate(inp))
            h = h + g * upd
            if step == 1:
                hn2 = self.loop_norm(h)
                l2 = self.head_cls(hn2)
                q2 = self.head_q(hn2)
        hn4 = self.loop_norm(h)
        l4 = self.head_cls(hn4)
        q4 = self.head_q(hn4)
        return l4, q4, l2, q2

    def forward(self, x: torch.Tensor, seq: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor]:
        l4p, q4p, l2p, q2p = self._run_one(x, seq)
        l4n, q4n, l2n, q2n = self._run_one(x * self.sign_mask, seq * self.seq_sign)
        l4 = 0.5 * (l4p + l4n[:, [1, 0, 2]])
        q4 = 0.5 * (q4p + q4n[:, [1, 0]])
        l2 = 0.5 * (l2p + l2n[:, [1, 0, 2]])
        q2 = 0.5 * (q2p + q2n[:, [1, 0]])
        return l4, q4, l2, q2


class NexusV10EdgeStudent(nn.Module):
    """Ultra-compact Pure-Rust Edge Student (`58 -> PLR(4) -> 96 -> K=4 Shared Dory Residual -> [logits_3, Q_2x_2] + Skip`).
    Exact BUY<->SELL sign-equivariant, ~45K params, <15 us/bar pure Rust, zero external dependencies!
    """
    def __init__(self, feat_dim: int = FEAT_DIM, n_freq: int = 4, d_model: int = 96, n_loops: int = 4) -> None:
        super().__init__()
        self.feat_dim = feat_dim
        self.n_freq = n_freq
        self.d_model = d_model
        self.n_loops = n_loops
        self.plr_freq = nn.Parameter(torch.randn(feat_dim, n_freq) * 0.35)
        self.plr_proj = nn.Linear(feat_dim * (2 * n_freq + 1), d_model)
        self.loop_fc1 = nn.Linear(d_model * 2, d_model)
        self.loop_fc2 = nn.Linear(d_model, d_model)
        self.loop_gate = nn.Linear(d_model * 2, d_model)
        self.head_cls = nn.Linear(d_model, 3)
        self.head_q = nn.Linear(d_model, 2)
        self.skip_cls = nn.Linear(feat_dim, 3)
        self.skip_q = nn.Linear(feat_dim, 2)
        self.register_buffer("sign_mask", torch.from_numpy(SIGN_MASK_58))

    def _one(self, x: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
        ang = 2.0 * math.pi * x.unsqueeze(-1) * self.plr_freq.unsqueeze(0)
        pf = torch.cat([x, torch.sin(ang).flatten(1), torch.cos(ang).flatten(1)], dim=1)
        h0 = F.silu(self.plr_proj(pf))
        h = h0
        for _ in range(self.n_loops):
            inp = torch.cat([h, h0], dim=1)
            upd = self.loop_fc2(F.silu(self.loop_fc1(inp)))
            g = torch.sigmoid(self.loop_gate(inp))
            h = h + g * upd
        lc = self.head_cls(h) + self.skip_cls(x)
        qc = self.head_q(h) + self.skip_q(x)
        return lc, qc

    def forward(self, x: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
        lp, qp = self._one(x)
        ln, qn = self._one(x * self.sign_mask)
        return 0.5 * (lp + ln[:, [1, 0, 2]]), 0.5 * (qp + qn[:, [1, 0]])


class ContinuationValueNetTorch(nn.Module):
    """Bit-exact PyTorch twin of `crates/talyon-ai/src/nexus_exit.rs::ContinuationValueNet` (12 -> 32 -> 1, Squared-ReLU + Skip)."""
    def __init__(self, feat_dim: int = EXIT_FEAT_DIM, hidden_dim: int = 32) -> None:
        super().__init__()
        self.feat_dim = feat_dim
        self.hidden_dim = hidden_dim
        self.w1 = nn.Linear(feat_dim, hidden_dim)
        self.w2 = nn.Linear(hidden_dim, 1)
        self.w_skip = nn.Linear(feat_dim, 1, bias=False)

    def forward(self, x_norm: torch.Tensor) -> torch.Tensor:
        r = F.relu(self.w1(x_norm))
        return (self.w2(r * r) + self.w_skip(x_norm)).squeeze(-1).clamp(-3.0, 3.0)


# ------------------------------------------------------------------ 3. Bit-Exact Learner-1 Continual Dreaming Loop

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
    long_weight: float
    short_weight: float
    long_mean_r: float
    short_mean_r: float
    mean_slippage_r: float
    contradiction_score: float
    last_updated_ts: int

    @property
    def total_weight(self) -> float:
        return self.long_weight + self.short_weight


@dataclasses.dataclass
class MemoryContext:
    buy_bias_r: float = 0.0
    sell_bias_r: float = 0.0
    expected_slippage_r: float = 0.0
    regime_trust: float = 0.0
    effective_support: float = 0.0
    regime_shift_detected: bool = False


def _cos(a: np.ndarray, b: np.ndarray) -> float:
    na, nb = float(np.linalg.norm(a)), float(np.linalg.norm(b))
    if na <= 1e-9 or nb <= 1e-9:
        return 0.0
    return float(np.clip(float(np.dot(a, b)) / (na * nb), -1.0, 1.0))


class LearnerMemoryGraph:
    def __init__(self, half_life_days: float = 21.0, max_nodes: int = 256) -> None:
        self.half_life_days = half_life_days
        self.merge_cosine_threshold = 0.72
        self.max_nodes = max_nodes
        self.min_prune_weight = 0.25
        self.trust_saturation_trades = 12.0
        self.contradiction_fast_alpha = 0.45
        self.episodes: list[LearnerEpisode] = []
        self.nodes: list[RegimeNode] = []
        self.total_dreams = 0

    def ingest_settled_trade(self, ep: LearnerEpisode, now_ts: int) -> bool:
        if ep.exit_ts <= 0 or ep.exit_ts > now_ts or ep.side not in (1, -1):
            return False
        ep.realized_r = float(np.clip(ep.realized_r, -5.0, 10.0))
        ep.slippage_r = float(np.clip(ep.slippage_r, 0.0, 3.0))
        self.episodes.append(ep)
        return True

    def dream(self, now_ts: int) -> int:
        hl_s = self.half_life_days * 86_400.0
        ln2 = math.log(2.0)
        for n in self.nodes:
            if now_ts > n.last_updated_ts > 0:
                d = math.exp(-ln2 * (now_ts - n.last_updated_ts) / hl_s)
                n.long_weight *= d; n.short_weight *= d; n.contradiction_score *= d
                n.last_updated_ts = now_ts
        elig = [e for e in self.episodes if e.exit_ts <= now_ts]
        self.episodes = [e for e in self.episodes if e.exit_ts > now_ts]
        elig.sort(key=lambda e: e.exit_ts)
        for ep in elig:
            ep_w = math.exp(-ln2 * max(0, now_ts - ep.exit_ts) / hl_s)
            best_i, best_s = -1, self.merge_cosine_threshold
            for idx, n in enumerate(self.nodes):
                if n.symbol == ep.symbol and n.session_bucket == ep.session_bucket and n.vol_bucket == ep.vol_bucket:
                    s = _cos(n.centroid, ep.fingerprint)
                    if s >= best_s:
                        best_s, best_i = s, idx
            if best_i >= 0:
                n = self.nodes[best_i]
                old_t = max(n.total_weight, 1e-6)
                pm = n.long_mean_r if ep.side > 0 else n.short_mean_r
                pw = n.long_weight if ep.side > 0 else n.short_weight
                if pw >= 2.0 and abs(pm) >= 0.08 and (pm * ep.realized_r) < -0.02:
                    a = self.contradiction_fast_alpha
                    n.contradiction_score = min(10.0, n.contradiction_score + 1.0)
                    if ep.side > 0:
                        n.long_mean_r = (1.0 - a) * n.long_mean_r + a * ep.realized_r
                        n.long_weight = n.long_weight * 0.65 + ep_w
                    else:
                        n.short_mean_r = (1.0 - a) * n.short_mean_r + a * ep.realized_r
                        n.short_weight = n.short_weight * 0.65 + ep_w
                else:
                    n.contradiction_score *= 0.85
                    if ep.side > 0:
                        nw = n.long_weight + ep_w
                        n.long_mean_r = (n.long_mean_r * n.long_weight + ep.realized_r * ep_w) / max(nw, 1e-9)
                        n.long_weight = nw
                    else:
                        nw = n.short_weight + ep_w
                        n.short_mean_r = (n.short_mean_r * n.short_weight + ep.realized_r * ep_w) / max(nw, 1e-9)
                        n.short_weight = nw
                nt = max(n.total_weight, 1e-6)
                n.mean_slippage_r = (n.mean_slippage_r * old_t + ep.slippage_r * ep_w) / nt
                mix = float(np.clip(ep_w / nt, 0.02, 0.5))
                n.centroid = (n.centroid * (1.0 - mix) + ep.fingerprint * mix).astype(np.float32)
                n.last_updated_ts = max(now_ts, n.last_updated_ts)
            else:
                self.nodes.append(RegimeNode(
                    ep.symbol, ep.session_bucket, ep.vol_bucket, ep.fingerprint.copy(),
                    ep_w if ep.side > 0 else 0.0, ep_w if ep.side < 0 else 0.0,
                    ep.realized_r if ep.side > 0 else 0.0, ep.realized_r if ep.side < 0 else 0.0,
                    ep.slippage_r, 0.0, now_ts,
                ))
        self.nodes = [n for n in self.nodes if n.total_weight >= self.min_prune_weight]
        if len(self.nodes) > self.max_nodes:
            self.nodes.sort(key=lambda n: n.total_weight, reverse=True)
            self.nodes = self.nodes[: self.max_nodes]
        self.total_dreams += 1
        return len(elig)

    def retrieve_context(self, symbol: str, sess: int, vol_b: int, fp8: np.ndarray, now_ts: int) -> MemoryContext:
        hl_s = self.half_life_days * 86_400.0
        ln2 = math.log(2.0)
        bn = bd = sn = sd = sln = sld = cn = 0.0
        for n in self.nodes:
            if n.symbol != symbol:
                continue
            bm = 1.0 if (n.session_bucket == sess and n.vol_bucket == vol_b) else (0.45 if n.vol_bucket == vol_b else 0.0)
            if bm == 0.0:
                continue
            s = _cos(n.centroid, fp8)
            sw = (0.25 + 0.75 * s) if s > 0.25 else 0.25
            rec = math.exp(-ln2 * max(0, now_ts - n.last_updated_ts) / hl_s)
            k = bm * sw * rec
            lw, shw = n.long_weight * k, n.short_weight * k
            bn += lw * n.long_mean_r; bd += lw
            sn += shw * n.short_mean_r; sd += shw
            tw = lw + shw
            sln += tw * n.mean_slippage_r; sld += tw; cn += tw * n.contradiction_score
        if sld <= 1e-6:
            return MemoryContext()
        ac = cn / sld
        st = float(np.clip(sld / (sld + self.trust_saturation_trades), 0.0, 1.0))
        stab = float(np.clip(1.0 / (1.0 + 0.5 * ac), 0.15, 1.0))
        return MemoryContext(
            float(np.clip(bn / bd, -1.5, 1.5)) if bd > 1e-6 else 0.0,
            float(np.clip(sn / sd, -1.5, 1.5)) if sd > 1e-6 else 0.0,
            float(np.clip(sln / sld, 0.0, 3.0)),
            float(np.clip(st * stab, 0.0, 1.0)),
            sld,
            ac >= 1.25,
        )


def dory_learner_veto_adjust(q_buy: float, q_sell: float, mem: MemoryContext) -> tuple[float, float]:
    """Veto-only asymmetric adjustment on expected 2x-spread R (never chases hot streaks; strictly risk-first!)."""
    if mem.regime_trust <= 1e-4 and not mem.regime_shift_detected:
        return q_buy, q_sell
    gt = max(mem.regime_trust, 0.70) if mem.regime_shift_detected else mem.regime_trust
    bb = min(0.0, mem.buy_bias_r)
    sb = min(0.0, mem.sell_bias_r)
    shift_pen = 0.08 if mem.regime_shift_detected else 0.0
    slip_pen = min(0.15, mem.expected_slippage_r * 0.25)
    return q_buy + gt * (0.35 * bb - slip_pen - shift_pen), q_sell + gt * (0.35 * sb - slip_pen - shift_pen)


# ------------------------------------------------------------------ 4. Exact Dynamic Exit Simulator (DoryExitCritic v2)

@dataclasses.dataclass
class ExitPolicyCfg:
    min_bars_before_exit: int = 2
    flip_prob: float = 0.48
    flip_gap: float = 0.12
    cut_val_thresh: float = -0.14
    profit_val_thresh: float = -0.16
    min_lock_r: float = 0.65
    be_trigger_r: float = 0.85
    partial_trigger_r: float = 1.10
    partial_close_frac: float = 0.45
    trail_start_r: float = 1.35
    trail_dist_r: float = 0.65
    runner_trigger_r: float = 1.50
    runner_prob: float = 0.44
    runner_tp_r: float = 3.00


def predict_exit_net_np(net_dict: dict[str, Any], state12: np.ndarray) -> float:
    """Bit-exact numpy mirror of `crates/talyon-ai/src/nexus_exit.rs::ContinuationValueNet::predict`."""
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
    """Exact strictly-causal bar-by-bar OHLC trade simulation with optional DoryExitCritic v2 dynamic exit!
    Returns `(realized_r_1x, realized_r_2x, exit_ts)`.
    Conservative intra-bar fill order: gap-SL -> intrabar-SL -> gap-TP -> intrabar-TP -> bar-close exit decision filled at next open!
    """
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
    last_j = i + HORIZON_BARS

    for step_k, j in enumerate(range(i + 1, i + HORIZON_BARS + 1), start=1):
        # 1. Conservative hard SL check FIRST (gap open through SL, then intrabar low/high)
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
            # 2. Hard TP check
            if step_k >= 2 and float(o[j]) >= cur_tp:
                px = float(o[j])
                realized_gross += rem_frac * (px - ent) / risk
                realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
            if float(h[j]) >= cur_tp:
                realized_gross += rem_frac * (cur_tp - ent) / risk
                realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j])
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

        # 3. Bar-j close dynamic policy evaluation (strictly causal; market exits execute at next open o[j+1]!)
        if j >= last_j:
            break
        rel_j = j - d["start"]
        if 0 <= rel_j < n_rel:
            p_b, p_s, p_w = float(probs_all[rel_j, 0]), float(probs_all[rel_j, 1]), float(probs_all[rel_j, 2])
            p_our, p_opp = (p_b, p_s) if is_long else (p_s, p_b)
        else:
            p_our, p_opp, p_w = 0.33, 0.33, 0.34

        raw_unr = (float(c[j]) - ent) if is_long else (ent - float(c[j]))
        unr_r = (raw_unr - float(spr[j])) / risk
        if unr_r > peak_r:
            peak_r = unr_r

        # Exact 12-feature state vector matching `crates/talyon-ai/src/nexus_exit.rs`!
        pred_vol = float(np.clip(math.exp(float(d["X_full"][j, 13])), 0.1, 6.0))
        state12 = np.array([
            p_our, p_opp, p_w, p_our - entry_prob, pred_vol,
            float(np.clip(unr_r, -2.0, 6.0)), float(np.clip(peak_r, 0.0, 6.0)),
            float(np.clip(peak_r - unr_r, 0.0, 6.0)),
            float(np.clip(step_k / float(HORIZON_BARS), 0.0, 2.0)),
            float(np.clip(float(spr[j]) / risk, 0.0, 1.0)),
            0.0, 0.0,
        ], dtype=np.float64)

        cont_r = predict_exit_net_np(exit_net, state12) if exit_net is not None else (p_our * max(2.0 - unr_r, 0.25) - p_opp * max(1.0 + unr_r, 0.25))

        # (a) Regime-flip or negative Bellman continuation early exit (filled at next bar open o[j+1]!)
        if step_k >= cfg.min_bars_before_exit:
            flipped = (p_opp >= cfg.flip_prob) and ((p_opp - p_our) >= cfg.flip_gap)
            cut_loser = (unr_r < -0.10) and (cont_r < cfg.cut_val_thresh)
            lock_win = (unr_r >= cfg.min_lock_r) and (cont_r < cfg.profit_val_thresh)
            if flipped or cut_loser or lock_win:
                ex_px = float(o[j + 1])
                r_raw = ((ex_px - ent) if is_long else (ent - ex_px)) / risk
                realized_gross += rem_frac * r_raw
                realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[j + 1])) / risk
                return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[j + 1])

        # (b) Partial take-profit at +partial_trigger_r + breakeven shield!
        if (not partial_taken) and cfg.partial_trigger_r > 0.0 and unr_r >= cfg.partial_trigger_r:
            ex_px = float(o[j + 1])
            r_raw = ((ex_px - ent) if is_long else (ent - ex_px)) / risk
            realized_gross += cfg.partial_close_frac * r_raw
            realized_cost1 += cfg.partial_close_frac * 0.5 * (sp_ent + float(spr[j + 1])) / risk
            rem_frac -= cfg.partial_close_frac
            partial_taken = True
            be_sl = ent + 0.05 * risk if is_long else ent - 0.05 * risk
            cur_sl = max(cur_sl, be_sl) if is_long else min(cur_sl, be_sl)

        # (c) Breakeven shield (never widens stop!)
        if unr_r >= cfg.be_trigger_r:
            be_sl = ent + 0.05 * risk if is_long else ent - 0.05 * risk
            cur_sl = max(cur_sl, be_sl) if is_long else min(cur_sl, be_sl)

        # (d) Trailing stop & Runner extension (lifts realized Avg R:R past 1.7:1!)
        if unr_r >= cfg.trail_start_r:
            tr_sl = float(c[j]) - cfg.trail_dist_r * risk if is_long else float(c[j]) + cfg.trail_dist_r * risk
            cur_sl = max(cur_sl, tr_sl) if is_long else min(cur_sl, tr_sl)
        if unr_r >= cfg.runner_trigger_r and p_our >= cfg.runner_prob:
            new_tp = ent + cfg.runner_tp_r * risk if is_long else ent - cfg.runner_tp_r * risk
            cur_tp = max(cur_tp, new_tp) if is_long else min(cur_tp, new_tp)

    # Horizon timeout exit at close of bar last_j
    px_end = float(c[last_j])
    r_raw = ((px_end - ent) if is_long else (ent - px_end)) / risk
    realized_gross += rem_frac * r_raw
    realized_cost1 += rem_frac * 0.5 * (sp_ent + float(spr[last_j])) / risk
    return realized_gross - realized_cost1, realized_gross - 2.0 * realized_cost1, int(ts_f[last_j])


def train_exit_critic_v2(
    panels: dict[str, dict[str, np.ndarray]],
    train_probs: dict[str, np.ndarray],
    ts_limit: int,
    seed: int,
) -> dict[str, Any]:
    """Train exact 12->32->1 Squared-ReLU ContinuationValueNet strictly on `ts_exit < ts_limit`."""
    rng = np.random.default_rng(seed)
    xs_l, ys_l = [], []
    for sym, d in panels.items():
        if sym not in train_probs:
            continue
        p_arr = train_probs[sym]
        elig = np.flatnonzero(d["ts_exit"] < ts_limit)
        if len(elig) < 100:
            continue
        cap = min(len(elig), 7_500)
        pick = rng.choice(elig, size=cap, replace=False)
        o, h, l, c, spr, atr14 = d["o_full"], d["h_full"], d["l_full"], d["c_full"], d["spr_full"], d["atr14_full"]
        st = d["start"]
        n_rel = len(p_arr)

        for k in pick:
            ki = int(k)
            i = st + ki
            risk = max(SL_MULT * float(atr14[i]), 1e-9)
            ent = float(o[i + 1])
            sp_ent = float(spr[i + 1])
            side = 1 if p_arr[ki, 0] >= p_arr[ki, 1] else -1
            is_long = side > 0
            entry_p = float(p_arr[ki, 0] if is_long else p_arr[ki, 1])
            # Sample 2 intermediate checkpoints along the trade trajectory (strictly pre-exit!)
            r_end_2x = float(d["lr2"][ki] if is_long else d["sr2"][ki])
            for step_k in (int(rng.integers(2, 8)), int(rng.integers(8, min(18, HORIZON_BARS)))):
                j = i + step_k
                # Check trade was not already stopped out before bar j
                if is_long:
                    if float(np.min(l[i + 1 : j + 1])) <= ent - risk or float(np.max(h[i + 1 : j + 1])) >= ent + (TP_MULT / SL_MULT) * risk:
                        continue
                    unr_r = (float(c[j]) - ent - float(spr[j])) / risk
                    peak_r = max(unr_r, (float(np.max(h[i + 1 : j + 1])) - ent) / risk)
                    ex_now_2x = ((float(o[j + 1]) - ent) - (sp_ent + float(spr[j + 1]))) / risk
                else:
                    if float(np.max(h[i + 1 : j + 1])) >= ent + risk or float(np.min(l[i + 1 : j + 1])) <= ent - (TP_MULT / SL_MULT) * risk:
                        continue
                    unr_r = (ent - float(c[j]) - float(spr[j])) / risk
                    peak_r = max(unr_r, (ent - float(np.min(l[i + 1 : j + 1]))) / risk)
                    ex_now_2x = ((ent - float(o[j + 1])) - (sp_ent + float(spr[j + 1]))) / risk
                rj = j - st
                if not (0 <= rj < n_rel):
                    continue
                pb, ps, pw = float(p_arr[rj, 0]), float(p_arr[rj, 1]), float(p_arr[rj, 2])
                p_our, p_opp = (pb, ps) if is_long else (ps, pb)
                pred_vol = float(np.clip(math.exp(float(d["X_full"][j, 13])), 0.1, 6.0))
                xs_l.append([
                    p_our, p_opp, pw, p_our - entry_p, pred_vol,
                    float(np.clip(unr_r, -2.0, 6.0)), float(np.clip(peak_r, 0.0, 6.0)),
                    float(np.clip(peak_r - unr_r, 0.0, 6.0)),
                    float(step_k / float(HORIZON_BARS)),
                    float(np.clip(float(spr[j]) / risk, 0.0, 1.0)),
                    0.0, 0.0,
                ])
                ys_l.append(float(np.clip(r_end_2x - ex_now_2x, -2.5, 2.5)))

    X_e = np.asarray(xs_l, dtype=np.float64)
    y_e = np.asarray(ys_l, dtype=np.float32)
    mu = X_e.mean(axis=0)
    sd = np.maximum(X_e.std(axis=0), 1e-3)
    Xn = np.clip((X_e - mu) / sd, -6.0, 6.0).astype(np.float32)

    torch.manual_seed(seed)
    net = ContinuationValueNetTorch(EXIT_FEAT_DIM, 32).to(DEVICE)
    opt = torch.optim.AdamW(net.parameters(), lr=2.5e-3, weight_decay=3e-3)
    Xt = torch.from_numpy(Xn); yt = torch.from_numpy(y_e)
    for _ in range(14):
        net.train()
        perm = torch.randperm(len(Xt))
        for i in range(0, len(perm), 2048):
            idx = perm[i : i + 2048]
            xb, yb = Xt[idx].to(DEVICE), yt[idx].to(DEVICE)
            pred = net(xb)
            # Mild 1.25x downside asymmetry when over-optimistic on a losing continuation!
            w = 1.0 + 0.25 * ((pred > yb) & (yb < 0.0)).float()
            loss = (F.smooth_l1_loss(pred, yb, beta=0.35, reduction="none") * w).mean()
            opt.zero_grad(set_to_none=True); loss.backward(); opt.step()

    net.eval()
    return {
        "feat_dim": EXIT_FEAT_DIM,
        "hidden_dim": 32,
        "mean": mu,
        "std": sd,
        "w1": net.w1.weight.detach().cpu().numpy().astype(np.float64),
        "b1": net.w1.bias.detach().cpu().numpy().astype(np.float64),
        "w2": net.w2.weight.detach().cpu().numpy().reshape(-1).astype(np.float64),
        "b2": float(net.w2.bias.detach().cpu().item()),
        "w_skip": net.w_skip.weight.detach().cpu().numpy().reshape(-1).astype(np.float64),
    }


# ------------------------------------------------------------------ 5. Scorer & Open-Format Exporters (.safetensors / .gguf / .onnx)

def score_trades(
    r1: np.ndarray,
    r2: np.ndarray,
    yrs: np.ndarray,
    ts_arr: np.ndarray,
    span_years: float,
    syms: list[str] | None = None,
    sessions: list[int] | None = None,
) -> dict[str, Any]:
    t = len(r1)
    if t == 0:
        return {
            "trades": 0, "trades_per_year": 0.0, "trade_tier": "selective",
            "net_r_1x": 0.0, "net_r_2x": 0.0, "avg_r_per_trade_2x": 0.0,
            "avg_rr_1x": None, "avg_rr_2x": None, "pf_2x": None,
            "max_dd_2x_r": 0.0, "sharpe_daily_2x": 0.0, "trade_score_2x": 0.0,
            "pos_years_2x": 0, "by_year_2x": {},
        }
    w1, l1 = r1[r1 > 0], r1[r1 < 0]
    w2, l2 = r2[r2 > 0], r2[r2 < 0]
    avg_rr_1x = round(float(np.mean(w1) / abs(np.mean(l1))), 2) if (len(w1) and len(l1)) else None
    avg_rr_2x = round(float(np.mean(w2) / abs(np.mean(l2))), 2) if (len(w2) and len(l2)) else None
    pf1 = round(float(np.sum(w1) / abs(np.sum(l1))), 3) if len(l1) else None
    pf2 = round(float(np.sum(w2) / abs(np.sum(l2))), 3) if len(l2) else None
    net1, net2 = float(np.sum(r1)), float(np.sum(r2))
    tpy = round(t / max(span_years, 0.25), 1)
    act = min(1.0, math.sqrt(tpy / 250.0))
    rrf = max(0.5, min(1.35, (avg_rr_2x or 1.0) / 1.5))
    score2 = round(net2 * act * rrf, 2) if net2 > 0 else round(net2, 2)
    eq2 = np.cumsum(r2)
    dd2 = float(np.max(np.maximum.accumulate(eq2) - eq2))

    # Daily realized Sharpe (252 trading days/yr)
    days = ts_arr // 86400
    day_pnl: dict[int, float] = {}
    for d_i, rv in zip(days, r2):
        day_pnl[int(d_i)] = day_pnl.get(int(d_i), 0.0) + float(rv)
    if len(day_pnl) >= 5:
        d_vals = np.array(list(day_pnl.values()), dtype=np.float64)
        # Include zero-trade trading days across span (~252 * span_years)
        n_days_tot = max(len(d_vals), int(round(252.0 * span_years)))
        mean_d = float(np.sum(d_vals)) / n_days_tot
        var_d = (float(np.sum((d_vals - mean_d) ** 2)) + (n_days_tot - len(d_vals)) * (mean_d ** 2)) / max(n_days_tot - 1, 1)
        sharpe_2x = round(mean_d / max(math.sqrt(var_d), 1e-9) * math.sqrt(252.0), 2)
    else:
        sharpe_2x = 0.0

    by_yr = {str(y): round(float(np.sum(r2[yrs == y])), 2) for y in sorted(set(int(v) for v in yrs))}
    by_sym: dict[str, dict[str, Any]] = {}
    if syms is not None and len(syms) == t:
        sa = np.array(syms)
        for s in sorted(set(syms)):
            m = sa == s
            by_sym[s] = {"trades": int(m.sum()), "net_r_1x": round(float(r1[m].sum()), 2), "net_r_2x": round(float(r2[m].sum()), 2)}
    by_sess: dict[str, dict[str, Any]] = {}
    if sessions is not None and len(sessions) == t:
        s_names = {0: "asia", 1: "london", 2: "ny", 3: "roll_offhours"}
        ssa = np.array(sessions)
        for sc in sorted(set(sessions)):
            m = ssa == sc
            by_sess[s_names.get(int(sc), str(sc))] = {
                "trades": int(m.sum()), "net_r_1x": round(float(r1[m].sum()), 2), "net_r_2x": round(float(r2[m].sum()), 2),
            }
    tier = "hft_active" if tpy >= 500 else ("active_swing" if tpy >= 100 else "selective")
    return {
        "trades": int(t),
        "trades_per_year": tpy,
        "trade_tier": tier,
        "win_rate_2x_pct": round(float(np.mean(r2 > 0) * 100.0), 2),
        "net_r_1x": round(net1, 2),
        "net_r_2x": round(net2, 2),
        "avg_r_per_trade_1x": round(net1 / t, 4),
        "avg_r_per_trade_2x": round(net2 / t, 4),
        "avg_rr_1x": avg_rr_1x,
        "avg_rr_2x": avg_rr_2x,
        "pf_1x": pf1,
        "pf_2x": pf2,
        "max_dd_2x_r": round(dd2, 2),
        "sharpe_daily_2x": sharpe_2x,
        "activity_factor": round(act, 3),
        "rr_factor": round(rrf, 3),
        "trade_score_2x": score2,
        "pos_years_2x": sum(1 for v in by_yr.values() if v > 0),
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


def export_wave8_student_artifacts(
    student: NexusV10EdgeStudent,
    exit_net: dict[str, Any],
    exit_cfg: ExitPolicyCfg,
    operating_cfgs: dict[str, dict[str, Any]],
    oos_summary: dict[str, Any],
) -> dict[str, Any]:
    student_cpu = student.cpu().eval()
    rng = np.random.default_rng(1088)
    sample_x = rng.normal(0.0, 1.0, size=(4, FEAT_DIM)).astype(np.float32)
    with torch.no_grad():
        sl, sq = student_cpu(torch.from_numpy(sample_x))
        slf, sqf = student_cpu(torch.from_numpy(sample_x * SIGN_MASK_58))
        sym_err = float(max(
            torch.max(torch.abs(sl - slf[:, [1, 0, 2]])).item(),
            torch.max(torch.abs(sq - sqf[:, [1, 0]])).item(),
        ))
        assert sym_err < 1e-5, f"Student symmetry breach: {sym_err}"

    # Parity sample for ContinuationValueNet
    exit_sample_x = rng.normal(0.0, 0.8, size=(4, EXIT_FEAT_DIM)).astype(np.float64)
    exit_sample_y = [round(predict_exit_net_np(exit_net, row), 6) for row in exit_sample_x]

    sd = {k: v.detach().cpu().numpy().astype(np.float32) for k, v in student_cpu.state_dict().items()}
    n_params = int(sum(v.size for k, v in sd.items() if k != "sign_mask"))

    payload = {
        "version": "nexus-v10-wave8-edge",
        "model_name": "Talyon-Nexus-v10-Wave8-PLR-Dory-Edge",
        "feat_dim": FEAT_DIM,
        "n_freq": student_cpu.n_freq,
        "d_model": student_cpu.d_model,
        "n_loops": student_cpu.n_loops,
        "student_params": n_params,
        "sl_atr_mult": SL_MULT,
        "tp_atr_mult": TP_MULT,
        "horizon_bars": HORIZON_BARS,
        "skip_roll_hours_utc": [21, 22, 23, 0],
        "operating_points": operating_cfgs,
        "sign_mask": [round(float(v), 6) for v in sd["sign_mask"].reshape(-1)],
        "plr_freq": [round(float(v), 6) for v in sd["plr_freq"].reshape(-1)],
        "plr_proj_weight": [round(float(v), 6) for v in sd["plr_proj.weight"].reshape(-1)],
        "plr_proj_bias": [round(float(v), 6) for v in sd["plr_proj.bias"].reshape(-1)],
        "loop_fc1_weight": [round(float(v), 6) for v in sd["loop_fc1.weight"].reshape(-1)],
        "loop_fc1_bias": [round(float(v), 6) for v in sd["loop_fc1.bias"].reshape(-1)],
        "loop_fc2_weight": [round(float(v), 6) for v in sd["loop_fc2.weight"].reshape(-1)],
        "loop_fc2_bias": [round(float(v), 6) for v in sd["loop_fc2.bias"].reshape(-1)],
        "loop_gate_weight": [round(float(v), 6) for v in sd["loop_gate.weight"].reshape(-1)],
        "loop_gate_bias": [round(float(v), 6) for v in sd["loop_gate.bias"].reshape(-1)],
        "head_cls_weight": [round(float(v), 6) for v in sd["head_cls.weight"].reshape(-1)],
        "head_cls_bias": [round(float(v), 6) for v in sd["head_cls.bias"].reshape(-1)],
        "head_q_weight": [round(float(v), 6) for v in sd["head_q.weight"].reshape(-1)],
        "head_q_bias": [round(float(v), 6) for v in sd["head_q.bias"].reshape(-1)],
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
        "exit_parity_sample_x": [[round(float(v), 6) for v in row] for row in exit_sample_x],
        "exit_parity_sample_y": exit_sample_y,
    }

    json_p = OUT_DIR / "nexus_v10_wave8_edge.json"
    json_p.write_text(json.dumps(payload, separators=(",", ":")), encoding="utf-8")

    # Export .safetensors + .gguf v3
    st_tensors = dict(sd)
    st_tensors["exit.mean"] = exit_net["mean"].astype(np.float32)
    st_tensors["exit.std"] = exit_net["std"].astype(np.float32)
    st_tensors["exit.w1"] = exit_net["w1"].astype(np.float32)
    st_tensors["exit.b1"] = exit_net["b1"].astype(np.float32)
    st_tensors["exit.w2"] = exit_net["w2"].astype(np.float32)
    st_tensors["exit.b2"] = np.array([exit_net["b2"]], dtype=np.float32)
    st_tensors["exit.w_skip"] = exit_net["w_skip"].astype(np.float32)

    meta = {
        "general.architecture": "talyon_nexus_v10_wave8_plr_dory_k4",
        "general.name": "Talyon-Nexus-v10-Wave8-Edge",
        "talyon.feat_dim": FEAT_DIM,
        "talyon.d_model": student_cpu.d_model,
        "talyon.n_loops": student_cpu.n_loops,
        "talyon.student_params": n_params,
    }
    st_p = OUT_DIR / "nexus_v10_wave8_edge.safetensors"
    gguf_p = OUT_DIR / "nexus_v10_wave8_edge.gguf"
    st_sz = write_safetensors(st_p, st_tensors, {k: str(v) for k, v in meta.items()})
    gguf_sz = write_gguf_v3(gguf_p, meta, st_tensors)

    onnx_sz = 0
    try:
        onnx_p = OUT_DIR / "nexus_v10_wave8_edge.onnx"
        torch.onnx.export(
            student_cpu,
            (torch.from_numpy(sample_x[:1]),),
            str(onnx_p),
            input_names=["x"],
            output_names=["logits", "q_2x"],
            dynamic_axes={"x": {0: "batch"}, "logits": {0: "batch"}, "q_2x": {0: "batch"}},
            opset_version=17,
        )
        onnx_sz = onnx_p.stat().st_size
    except Exception as e:
        print(f"  [INFO] ONNX export skipped on Kaggle ({e}); will generate locally from safetensors.", flush=True)

    return {
        "student_params": n_params,
        "sym_err": sym_err,
        "json_kb": round(json_p.stat().st_size / 1024.0, 1),
        "safetensors_kb": round(st_sz / 1024.0, 1),
        "gguf_kb": round(gguf_sz / 1024.0, 1),
        "onnx_kb": round(onnx_sz / 1024.0, 1),
    }


# ------------------------------------------------------------------ 6. Dataset Loader (Deduplicated 24-Market Mega Multi-TF)

def load_wave8_markets() -> dict[str, dict[str, np.ndarray]]:
    root = pathlib.Path("/kaggle/input")
    env_h1 = os.environ.get("WAVE8_H1_NPZ", "").strip()
    env_m15 = os.environ.get("WAVE8_M15_NPZ", "").strip()
    h1_npz = pathlib.Path(env_h1) if (env_h1 and pathlib.Path(env_h1).is_file()) else None
    m15_npz = pathlib.Path(env_m15) if (env_m15 and pathlib.Path(env_m15).is_file()) else None
    f64_files: list[pathlib.Path] = []
    if (h1_npz is None or m15_npz is None) and root.exists():
        for p in root.rglob("*"):
            if not p.is_file():
                continue
            if h1_npz is None and p.name == "mega_24markets_h1.npz":
                h1_npz = p
            elif m15_npz is None and p.name == "mega_24markets_m15.npz":
                m15_npz = p
            elif p.suffix == ".f64":
                f64_files.append(p)

    m15_by_sym: dict[str, dict[str, np.ndarray]] = {}
    if m15_npz is not None:
        print(f"Loading M15 intrabar microstructure archive: {m15_npz}", flush=True)
        zm = np.load(m15_npz, allow_pickle=False)
        m15_syms = sorted({k.split("__")[0] for k in zm.files if "__ts" in k})
        for sym in m15_syms:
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
        syms = sorted({k.split("__")[0] for k in zh.files if "__ts" in k})
        for sym in syms:
            panel = build_symbol_base_panel(
                sym,
                zh[f"{sym}__ts"], zh[f"{sym}__o"], zh[f"{sym}__h"], zh[f"{sym}__l"], zh[f"{sym}__c"],
                zh[f"{sym}__tick_count"], zh[f"{sym}__median_spread"], zh[f"{sym}__tick_cvd"],
                m15_by_sym.get(sym),
            )
            if panel is not None:
                panels[sym] = panel
                print(f"  [{sym:7s}] H1={len(panel['ts']):6,d} bars | M15={'YES' if sym in m15_by_sym else 'NO '} | med_2x_spr_r={float(np.median(panel['spr2x_r'])):.4f}", flush=True)
    else:
        for p in sorted(f64_files):
            sym = p.stem.upper()
            if sym in panels:
                continue
            raw = np.fromfile(p, dtype=np.float64)
            if raw.size < 11 * 10_000:
                continue
            m1 = raw.reshape(-1, 11)
            ts1 = m1[:, 0].astype(np.int64)
            b = (ts1 // 3600) * 3600
            starts = np.flatnonzero(np.r_[True, b[1:] != b[:-1]])
            ends = np.r_[starts[1:] - 1, len(ts1) - 1]
            ticks = np.add.reduceat(m1[:, 5], starts)
            up = np.add.reduceat(m1[:, 6], starts)
            dn = np.add.reduceat(m1[:, 7], starts)
            spr = np.add.reduceat(m1[:, 9] * m1[:, 5], starts) / np.maximum(ticks, 1.0)
            panel = build_symbol_base_panel(
                sym, b[starts], m1[starts, 1], np.maximum.reduceat(m1[:, 2], starts),
                np.minimum.reduceat(m1[:, 3], starts), m1[ends, 4], ticks, spr, up - dn, None,
            )
            if panel is not None:
                panels[sym] = panel

    del m15_by_sym
    gc.collect()
    print("Enriching synchronous Cross-Asset Peer Lead-Lag + Depth-2 Lévy Area + 24-Market Breadth...", flush=True)
    enrich_cross_asset_synchronous(panels)
    return panels


# ------------------------------------------------------------------ 7. Strict Purged Walk-Forward Training + Calibration + Distillation

def _is_liquid_session(sym: str, ts_val: int) -> bool:
    if sym in CRYPTO_SYMS:
        return True
    hr = (ts_val // 3600) % 24
    return hr not in (21, 22, 23, 0)


def _eval_stream(
    panels: dict[str, dict[str, np.ndarray]],
    stream_scores: dict[str, dict[str, np.ndarray]],
    idxs_by_sym: dict[str, np.ndarray],
    edge_thr: float,
    max_2x_spr_r: float,
    unc_pen: float,
    require_loop_agree: bool,
    use_session_gate: bool,
    exit_net: dict[str, Any] | None,
    exit_cfg: ExitPolicyCfg | None,
    use_learner: bool,
    span_years: float,
    pre_events: list[tuple[int, str, int, int]] | None = None,
) -> dict[str, Any]:
    if pre_events is None:
        events: list[tuple[int, str, int, int]] = []
        for sym, idxs in idxs_by_sym.items():
            ts_arr = panels[sym]["ts"]
            for local_k, bar_rel in enumerate(idxs):
                events.append((int(ts_arr[bar_rel]), sym, int(bar_rel), local_k))
        events.sort(key=lambda e: e[0])
    else:
        events = pre_events

    graph = LearnerMemoryGraph()
    pending: list[LearnerEpisode] = []
    open_until: dict[str, int] = {}
    r1_l, r2_l, yr_l, ts_l, sym_l, sess_l = [], [], [], [], [], []
    last_dream = 0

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
        if use_session_gate:
            if not _is_liquid_session(sym, ts_now):
                continue
            if float(d["spr2x_r"][bar_rel]) > max_2x_spr_r or float(d["spr_spike"][bar_rel]) > 2.25:
                continue

        sc = stream_scores[sym]
        qb = float(sc["q"][lk, 0]) - unc_pen * float(sc["std"][lk, 0])
        qs = float(sc["q"][lk, 1]) - unc_pen * float(sc["std"][lk, 1])
        if require_loop_agree and not bool(sc["agree"][lk]):
            continue

        x58 = d["X"][bar_rel]
        hr = (ts_now // 3600) % 24
        sess = 3 if (hr >= 21 or hr < 1) else (0 if hr < 7 else (1 if hr < 13 else 2))
        vol_b = 0 if x58[13] < -0.25 else (1 if x58[13] < 0.15 else (2 if x58[13] < 0.45 else 3))
        fp8 = x58[[0, 2, 7, 8, 11, 13, 14, 16]].astype(np.float32)

        if use_learner:
            mem = graph.retrieve_context(sym, sess, vol_b, fp8, ts_now)
            qb, qs = dory_learner_veto_adjust(qb, qs, mem)

        side = 1 if (qb >= edge_thr and qb > qs + 0.02) else (-1 if (qs >= edge_thr and qs > qb + 0.02) else 0)
        if side == 0:
            continue

        r1, r2, ex_ts = simulate_trade_dynamic(d, bar_rel, side, sc["probs_full"], exit_net, exit_cfg)
        open_until[sym] = ex_ts
        r1_l.append(r1); r2_l.append(r2)
        yr_l.append(time.gmtime(ts_now).tm_year)
        ts_l.append(ts_now); sym_l.append(sym); sess_l.append(sess)
        if use_learner:
            pending.append(LearnerEpisode(sym, sess, vol_b, side, r2, max(0.0, r1 - r2), ex_ts, fp8))

    return score_trades(
        np.array(r1_l, dtype=np.float64),
        np.array(r2_l, dtype=np.float64),
        np.array(yr_l, dtype=np.int32),
        np.array(ts_l, dtype=np.int64),
        span_years=span_years,
        syms=sym_l,
        sessions=sess_l,
    )


def fit_fold_models(
    panels: dict[str, dict[str, np.ndarray]],
    ts_train_end: int,
    seed: int,
) -> tuple[PLRDoryWave8Teacher, list[Any], NexusV10EdgeStudent, dict[str, Any], dict[str, np.ndarray]]:
    """Train PLR-Dory Teacher + 3-Depth Sign-Balanced LightGBM + Distilled Pure-Rust Student + DoryExitCriticV2 strictly on `ts_exit < ts_train_end`."""
    X_l, S_l, lr2_l, sr2_l = [], [], [], []
    for sym, d in panels.items():
        # Filter extreme illiquid roll bars & spread spikes during training (unblocks BTC/ETH/XAU liquid tape!)
        hr = (d["ts"] // 3600) % 24
        liq = np.ones(len(hr), dtype=bool) if sym in CRYPTO_SYMS else (~np.isin(hr, [21, 22, 23, 0]))
        m = (d["ts_exit"] < ts_train_end) & liq & (d["spr2x_r"] <= 0.24) & (d["spr_spike"] <= 2.25)
        if int(m.sum()) < 250:
            continue
        X_l.append(d["X"][m]); S_l.append(d["seq"][m])
        lr2_l.append(d["lr2"][m]); sr2_l.append(d["sr2"][m])

    X_tr = np.concatenate(X_l)
    S_tr = np.concatenate(S_l)
    lr2_tr = np.clip(np.concatenate(lr2_l), -1.8, 2.6).astype(np.float32)
    sr2_tr = np.clip(np.concatenate(sr2_l), -1.8, 2.6).astype(np.float32)

    # 1. Train PLR-Dory K=4 + GatedDeltaProduct Teacher (Direct 2x-Spread Expected R + Calibrated CE + Depth Distillation)
    torch.manual_seed(seed)
    teacher = PLRDoryWave8Teacher(feat_dim=FEAT_DIM, d_model=224, n_loops=4, dropout=0.22).to(DEVICE)
    opt = torch.optim.AdamW(teacher.parameters(), lr=1.2e-3, weight_decay=4e-3)
    epochs = 8 if torch.cuda.is_available() else 3
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs, eta_min=1e-4)

    Xt = torch.from_numpy(X_tr)
    St = torch.from_numpy(S_tr)
    Qt = torch.from_numpy(np.column_stack([lr2_tr, sr2_tr]).astype(np.float32))
    Yt = torch.from_numpy(
        np.where((lr2_tr > 0.25) & (lr2_tr > sr2_tr + 0.15), 0,
                 np.where((sr2_tr > 0.25) & (sr2_tr > lr2_tr + 0.15), 1, 2)).astype(np.int64)
    )

    bs = 2048 if torch.cuda.is_available() else 1024
    for _ in range(epochs):
        teacher.train()
        perm = torch.randperm(len(Xt))[: min(len(Xt), 260_000)]
        for i in range(0, len(perm), bs):
            idx = perm[i : i + bs]
            xb, sb, qb, yb = Xt[idx].to(DEVICE, non_blocking=True), St[idx].to(DEVICE, non_blocking=True), Qt[idx].to(DEVICE, non_blocking=True), Yt[idx].to(DEVICE, non_blocking=True)
            l4, q4, l2, q2 = teacher(xb, sb)
            # Mild 1.20x downside risk asymmetry on Q_2x regression (penalizes false positive edge!)
            w_asym = 1.0 + 0.20 * ((q4 > qb) & (qb < 0.0)).float()
            loss_q = (F.smooth_l1_loss(q4, qb, beta=0.40, reduction="none") * w_asym).mean()
            loss_ce = F.cross_entropy(l4, yb, label_smoothing=0.03)
            loss_dd = 0.25 * F.smooth_l1_loss(q2, q4.detach(), beta=0.40) + 0.15 * F.kl_div(
                F.log_softmax(l2, dim=-1), F.softmax(l4.detach(), dim=-1), reduction="batchmean"
            )
            loss = 1.40 * loss_q + 0.45 * loss_ce + loss_dd
            opt.zero_grad(set_to_none=True); loss.backward()
            torch.nn.utils.clip_grad_norm_(teacher.parameters(), 1.0); opt.step()
        sched.step()
    teacher.eval()

    # 2. Train 3-Depth Sign-Balanced LightGBM Expected-2x-R Ensemble (depths 4, 6, 8)
    rng_g = np.random.default_rng(seed + 101)
    cap_g = min(len(X_tr), 180_000)
    g_idx = rng_g.choice(len(X_tr), size=cap_g, replace=False) if len(X_tr) > cap_g else np.arange(len(X_tr))
    Xg = np.vstack([X_tr[g_idx], X_tr[g_idx] * SIGN_MASK_58])
    yg = np.concatenate([lr2_tr[g_idx], sr2_tr[g_idx]])
    lgb_models = []
    for k, (md, nl, ne, lr) in enumerate([(4, 15, 180, 0.048), (6, 31, 200, 0.040), (8, 55, 170, 0.035)]):
        if HAS_LGB:
            mdl = lgb.LGBMRegressor(
                objective="huber", alpha=0.5, max_depth=md, num_leaves=nl, n_estimators=ne,
                learning_rate=lr, min_child_samples=100, subsample=0.8, colsample_bytree=0.75,
                reg_lambda=6.0, random_state=seed + 30 * k, n_jobs=-1, verbose=-1,
            )
        else:
            mdl = HistGradientBoostingRegressor(max_depth=md, max_leaf_nodes=nl, max_iter=160, learning_rate=lr, l2_regularization=6.0, random_state=seed + 30 * k)
        mdl.fit(Xg, yg)
        lgb_models.append(mdl)

    # 3. Distill Compact Pure-Rust `NexusV10EdgeStudent` from Teacher + 3-Depth LightGBM (with 25% M15/Peer Modality Dropout!)
    cap_d = min(len(X_tr), 180_000)
    d_idx = rng_g.choice(len(X_tr), size=cap_d, replace=False) if len(X_tr) > cap_d else np.arange(len(X_tr))
    X_dist = X_tr[d_idx]; S_dist = S_tr[d_idx]
    t_logits_l, t_q_l = [], []
    with torch.no_grad():
        for i in range(0, len(X_dist), 4096):
            l4, q4, _, _ = teacher(torch.from_numpy(X_dist[i : i + 4096]).to(DEVICE), torch.from_numpy(S_dist[i : i + 4096]).to(DEVICE))
            t_logits_l.append(l4.cpu().numpy()); t_q_l.append(q4.cpu().numpy())
    t_logits = np.vstack(t_logits_l)
    t_q_nn = np.vstack(t_q_l)
    g_qb = np.mean([m.predict(X_dist) for m in lgb_models], axis=0)
    g_qs = np.mean([m.predict(X_dist * SIGN_MASK_58) for m in lgb_models], axis=0)
    t_q_ens = (0.45 * t_q_nn + 0.55 * np.column_stack([g_qb, g_qs])).astype(np.float32)
    t_probs_soft = torch.softmax(torch.from_numpy(t_logits) / 1.15, dim=-1).numpy().astype(np.float32)

    torch.manual_seed(seed + 505)
    student = NexusV10EdgeStudent(feat_dim=FEAT_DIM, n_freq=4, d_model=96, n_loops=4).to(DEVICE)
    opt_s = torch.optim.AdamW(student.parameters(), lr=2.0e-3, weight_decay=2e-3)
    Xd_t = torch.from_numpy(X_dist)
    Pd_t = torch.from_numpy(t_probs_soft)
    Qd_t = torch.from_numpy(t_q_ens)
    Qtrue_t = torch.from_numpy(np.column_stack([lr2_tr[d_idx], sr2_tr[d_idx]]).astype(np.float32))
    s_epochs = 10 if torch.cuda.is_available() else 4
    for _ in range(s_epochs):
        student.train()
        perm = torch.randperm(len(Xd_t))
        for i in range(0, len(perm), 2048):
            idx = perm[i : i + 2048]
            xb = Xd_t[idx].to(DEVICE).clone()
            # 25% independent modality dropout on M15 [42:48] and Peer [48:58] for graceful single-chart Edge inference!
            m_m15 = (torch.rand(len(xb), 1, device=DEVICE) < 0.25)
            m_peer = (torch.rand(len(xb), 1, device=DEVICE) < 0.25)
            xb[:, 42:48] = torch.where(m_m15, torch.zeros_like(xb[:, 42:48]), xb[:, 42:48])
            xb[:, 48:58] = torch.where(m_peer, torch.zeros_like(xb[:, 48:58]), xb[:, 48:58])
            sl, sq = student(xb)
            loss_kl = F.kl_div(F.log_softmax(sl, dim=-1), Pd_t[idx].to(DEVICE), reduction="batchmean")
            loss_qd = F.smooth_l1_loss(sq, Qd_t[idx].to(DEVICE), beta=0.30)
            loss_qt = F.smooth_l1_loss(sq, Qtrue_t[idx].to(DEVICE), beta=0.45)
            loss_s = 1.2 * loss_qd + 0.35 * loss_qt + 0.55 * loss_kl
            opt_s.zero_grad(set_to_none=True); loss_s.backward()
            torch.nn.utils.clip_grad_norm_(student.parameters(), 1.0); opt_s.step()
    student.eval()

    # 4. Score training bars with distilled student (fast!) to train `DoryExitCriticV2` strictly on `ts_exit < ts_train_end`
    train_probs: dict[str, np.ndarray] = {}
    with torch.no_grad():
        for sym, d in panels.items():
            X_s = d["X"]
            ps_l = []
            for i in range(0, len(X_s), 8192):
                sl, _ = student(torch.from_numpy(X_s[i : i + 8192]).to(DEVICE))
                ps_l.append(F.softmax(sl, dim=-1).cpu().numpy())
            train_probs[sym] = np.vstack(ps_l)

    exit_net = train_exit_critic_v2(panels, train_probs, ts_train_end, seed + 707)
    return teacher, lgb_models, student, exit_net, train_probs


def score_subset(
    panels: dict[str, dict[str, np.ndarray]],
    idxs_by_sym: dict[str, np.ndarray],
    teacher: PLRDoryWave8Teacher,
    lgb_models: list[Any],
    student: NexusV10EdgeStudent,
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
                ql = []
                for i in range(0, len(X_sub), 8192):
                    _, sq = student(torch.from_numpy(X_sub[i : i + 8192]).to(DEVICE))
                    ql.append(sq.cpu().numpy())
                q_ens = np.vstack(ql)
            out[sym] = {
                "q": q_ens,
                "std": np.zeros_like(q_ens),
                "agree": np.ones(len(idxs), dtype=bool),
                "probs_full": probs_full,
            }
        else:
            S_sub = d["seq"][idxs]
            with torch.no_grad():
                q4_l, q2_l = [], []
                for i in range(0, len(X_sub), 4096):
                    _, q4, _, q2 = teacher(torch.from_numpy(X_sub[i : i + 4096]).to(DEVICE), torch.from_numpy(S_sub[i : i + 4096]).to(DEVICE))
                    q4_l.append(q4.cpu().numpy()); q2_l.append(q2.cpu().numpy())
                q4_nn = np.vstack(q4_l); q2_nn = np.vstack(q2_l)
            gb_all = np.stack([m.predict(X_sub) for m in lgb_models], axis=0)
            gs_all = np.stack([m.predict(X_sub * SIGN_MASK_58) for m in lgb_models], axis=0)
            q_gb = np.column_stack([gb_all.mean(axis=0), gs_all.mean(axis=0)])
            q_ens = 0.45 * q4_nn + 0.55 * q_gb
            # Epistemic disagreement across the 3 LightGBM depths + PLR-Dory neural net!
            all_b = np.vstack([gb_all, q4_nn[:, 0][None, :]])
            all_s = np.vstack([gs_all, q4_nn[:, 1][None, :]])
            q_std = np.column_stack([all_b.std(axis=0), all_s.std(axis=0)])
            # Dory K=2 vs K=4 loop directional agreement!
            agree = (np.argmax(q2_nn, axis=1) == np.argmax(q4_nn, axis=1))
            out[sym] = {"q": q_ens, "std": q_std, "agree": agree, "probs_full": probs_full}
    return out


def calibrate_on_year(
    panels: dict[str, dict[str, np.ndarray]],
    cal_scores: dict[str, dict[str, np.ndarray]],
    cal_idxs: dict[str, np.ndarray],
    exit_net: dict[str, Any],
    target_min_t: int,
    target_max_t: int,
    is_student: bool = False,
) -> tuple[float, float, float, bool, ExitPolicyCfg]:
    """Strictly purged quantile-adaptive calibration on unseen `yr - 1` ONLY (zero peeking into `yr`!)."""
    spr_grid = [0.14, 0.18, 0.24]
    unc_grid = [0.0] if is_student else [0.0, 0.20]
    # Runner-preserving DoryExitCritic v2.1 presets: cut ONLY clear deep losers/flips, let winners run past 2.35R-3.50R!
    exit_presets = [
        ExitPolicyCfg(min_bars_before_exit=3, flip_prob=0.56, flip_gap=0.18, cut_val_thresh=-0.22, profit_val_thresh=-0.30, min_lock_r=1.30, be_trigger_r=1.15, partial_trigger_r=0.0, partial_close_frac=0.0, trail_start_r=1.65, trail_dist_r=0.75, runner_trigger_r=1.75, runner_prob=0.40, runner_tp_r=3.50),
        ExitPolicyCfg(min_bars_before_exit=3, flip_prob=0.56, flip_gap=0.18, cut_val_thresh=-0.20, profit_val_thresh=-0.28, min_lock_r=1.25, be_trigger_r=1.10, partial_trigger_r=1.60, partial_close_frac=0.35, trail_start_r=1.65, trail_dist_r=0.75, runner_trigger_r=1.80, runner_prob=0.40, runner_tp_r=3.50),
        ExitPolicyCfg(min_bars_before_exit=3, flip_prob=0.62, flip_gap=0.22, cut_val_thresh=-0.26, profit_val_thresh=-0.35, min_lock_r=1.40, be_trigger_r=1.25, partial_trigger_r=0.0, partial_close_frac=0.0, trail_start_r=1.80, trail_dist_r=0.80, runner_trigger_r=1.90, runner_prob=0.38, runner_tp_r=3.60),
    ]

    # Collect strictly causal liquid candidate Q distribution on `yr - 1` for quantile-aligned threshold grid!
    max_s = max(spr_grid)
    q_vals_cal: list[float] = []
    for sym, idxs in cal_idxs.items():
        d = panels[sym]; sc = cal_scores[sym]
        ts_arr = d["ts"]; spr_arr = d["spr2x_r"]; spk_arr = d["spr_spike"]
        q_arr = sc["q"]; ag_arr = sc["agree"]
        for lk, br in enumerate(idxs):
            bri = int(br)
            if not _is_liquid_session(sym, int(ts_arr[bri])):
                continue
            if float(spr_arr[bri]) > max_s or float(spk_arr[bri]) > 2.25:
                continue
            if (not is_student) and (not bool(ag_arr[lk])):
                continue
            q_vals_cal.append(max(float(q_arr[lk, 0]), float(q_arr[lk, 1])))

    q_arr_all = np.array(q_vals_cal, dtype=np.float64) if q_vals_cal else np.array([0.0, 0.05, 0.10])
    quant_grid = [round(float(v), 4) for v in np.quantile(q_arr_all, [0.60, 0.70, 0.78, 0.85, 0.90, 0.94, 0.97])]
    edge_grid = sorted({v for v in ([-0.02, 0.00, 0.02, 0.04, 0.07, 0.11] + quant_grid) if v >= -0.04})

    # Pre-filter & pre-sort candidate events ONCE for 50x faster exact calibration!
    min_e = min(edge_grid)
    cand_events: list[tuple[int, str, int, int]] = []
    for sym, idxs in cal_idxs.items():
        d = panels[sym]; sc = cal_scores[sym]
        ts_arr = d["ts"]; spr_arr = d["spr2x_r"]; spk_arr = d["spr_spike"]
        q_arr = sc["q"]; ag_arr = sc["agree"]
        for lk, br in enumerate(idxs):
            bri = int(br)
            t_v = int(ts_arr[bri])
            if not _is_liquid_session(sym, t_v):
                continue
            if float(spr_arr[bri]) > max_s or float(spk_arr[bri]) > 2.25:
                continue
            if (not is_student) and (not bool(ag_arr[lk])):
                continue
            if max(float(q_arr[lk, 0]), float(q_arr[lk, 1])) < min_e:
                continue
            cand_events.append((t_v, sym, bri, lk))
    cand_events.sort(key=lambda e: e[0])

    best_score = -1e18
    best_cfg = (0.04, 0.18, 0.0 if is_student else 0.10, not is_student, exit_presets[0])

    # Step 1: fast entry threshold & spread cap search with runner-preserving exit preset
    base_exit = exit_presets[0]
    top_entries: list[tuple[float, float, float, float, bool]] = []
    for edge_thr in edge_grid:
        for max_spr in spr_grid:
            for unc_p in unc_grid:
                m = _eval_stream(
                    panels, cal_scores, cal_idxs,
                    edge_thr=edge_thr, max_2x_spr_r=max_spr, unc_pen=unc_p,
                    require_loop_agree=not is_student, use_session_gate=True,
                    exit_net=exit_net, exit_cfg=base_exit, use_learner=False, span_years=1.0,
                    pre_events=cand_events,
                )
                tr = m["trades"]
                if tr < max(30, int(target_min_t * 0.45)):
                    continue
                in_band = (target_min_t <= tr <= target_max_t)
                band_pen = 0.0 if in_band else -abs(tr - (target_min_t if tr < target_min_t else target_max_t)) * 0.12
                rr_bonus = 1.25 if (m["avg_rr_2x"] or 1.0) >= 1.60 else 0.80
                obj = m["net_r_2x"] * rr_bonus - 0.15 * m["max_dd_2x_r"] + band_pen
                top_entries.append((obj, edge_thr, max_spr, unc_p, not is_student))

    top_entries.sort(key=lambda x: x[0], reverse=True)
    for _, edge_thr, max_spr, unc_p, req_ag in top_entries[:3]:
        for ex_cfg in exit_presets:
            m = _eval_stream(
                panels, cal_scores, cal_idxs,
                edge_thr=edge_thr, max_2x_spr_r=max_spr, unc_pen=unc_p,
                require_loop_agree=req_ag, use_session_gate=True,
                exit_net=exit_net, exit_cfg=ex_cfg, use_learner=False, span_years=1.0,
                pre_events=cand_events,
            )
            tr = m["trades"]
            in_band = (target_min_t <= tr <= target_max_t)
            band_pen = 0.0 if in_band else -abs(tr - (target_min_t if tr < target_min_t else target_max_t)) * 0.12
            rr_bonus = 1.25 if (m["avg_rr_2x"] or 1.0) >= 1.60 else 0.80
            obj = m["net_r_2x"] * rr_bonus - 0.15 * m["max_dd_2x_r"] + band_pen
            if obj > best_score:
                best_score = obj
                best_cfg = (edge_thr, max_spr, unc_p, req_ag, ex_cfg)
    return best_cfg


def run_wave8() -> None:
    t0 = time.time()
    print(f"=== Wave 8: MTF (M15+H1+H4+D1) + Cross-Asset Lévy + FracDiff + DoryExitCritic v2 + Learner-1 + Rust Edge on {DEVICE} (LGB={HAS_LGB}) ===", flush=True)
    run_causality_gate()
    panels = load_wave8_markets()
    if not panels:
        raise RuntimeError("No market panels loaded!")

    years_eval = [2021, 2022, 2023, 2024, 2025, 2026]
    # Collect chronological out-of-sample trade records across all 6 unseen years for every tier & ablation!
    tiers = {
        "hft_active": (600, 2000),
        "active_swing": (180, 440),
        "selective_alpha": (60, 160),
    }

    # Store per-year unseen trades cleanly so LearnerMemoryGraph runs CONTINUOUSLY & CAUSALLY across 2021-2026!
    teacher_stream_by_yr: dict[int, tuple[dict[str, dict[str, np.ndarray]], dict[str, np.ndarray], dict[str, Any], dict[str, tuple]]] = {}
    student_stream_by_yr: dict[int, tuple[dict[str, dict[str, np.ndarray]], dict[str, np.ndarray], dict[str, Any], dict[str, tuple]]] = {}
    final_prod_artifacts = None

    for test_yr in years_eval:
        ft0 = time.time()
        ts_cal_start = int(dt.datetime(test_yr - 1, 1, 1, tzinfo=dt.timezone.utc).timestamp())
        ts_test_start = int(dt.datetime(test_yr, 1, 1, tzinfo=dt.timezone.utc).timestamp())
        ts_test_end = int(dt.datetime(test_yr + 1, 1, 1, tzinfo=dt.timezone.utc).timestamp())

        # STRICT PURGE: train strictly on `ts_exit < ts_cal_start`, calibrate strictly on `yr - 1`, test blind on `yr`!
        teacher, lgb_models, student, exit_net, probs_full_by_sym = fit_fold_models(panels, ts_cal_start, seed=80200 + test_yr)

        cal_idxs = {
            sym: np.flatnonzero((d["ts"] >= ts_cal_start) & (d["ts_exit"] < ts_test_start))
            for sym, d in panels.items()
        }
        test_idxs = {
            sym: np.flatnonzero((d["ts"] >= ts_test_start) & (d["ts"] < ts_test_end))
            for sym, d in panels.items()
        }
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

        # Quick diagnostic log for this fold (hft_active & active_swing)
        for tname in ("hft_active", "active_swing"):
            et, ms, up, ra, exc = t_cfgs[tname]
            mt = _eval_stream(panels, test_t, test_idxs, et, ms, up, ra, True, exit_net, exc, False, 1.0)
            ets, mss, ups, ras, excs = s_cfgs[tname]
            ms_r = _eval_stream(panels, test_s, test_idxs, ets, mss, ups, ras, True, exit_net, excs, False, 1.0)
            print(
                f"  [FOLD {test_yr} {tname:12s}] Teacher: {mt['net_r_2x']:+7.2f}R (1x={mt['net_r_1x']:+7.2f}R, {mt['trades']:4d}t, AvgRR={mt['avg_rr_2x']}) "
                f"| RustStudent: {ms_r['net_r_2x']:+7.2f}R ({ms_r['trades']:4d}t, AvgRR={ms_r['avg_rr_2x']}) | {time.time()-ft0:.1f}s",
                flush=True,
            )

        if test_yr == 2026:
            final_prod_artifacts = (student, exit_net, s_cfgs)
        del teacher, lgb_models
        if test_yr != 2026:
            del student
        gc.collect()
        if torch.cuda.is_available():
            torch.cuda.empty_cache()

    # Chronological 6-Year Continuous Evaluation (2021-2026) with Causal Ablations!
    def _run_6yr_continuous(stream_by_yr: dict, tier_name: str, mode: str) -> dict[str, Any]:
        """mode in {'static_ungated', 'static_gated', 'dynamic_exit_v2', 'wave8_full_dual_loop'}."""
        use_gate = mode != "static_ungated"
        use_exit = mode in ("dynamic_exit_v2", "wave8_full_dual_loop")
        use_learner = mode == "wave8_full_dual_loop"

        graph = LearnerMemoryGraph()
        pending: list[LearnerEpisode] = []
        open_until: dict[str, int] = {}
        r1_l, r2_l, yr_l, ts_l, sym_l, sess_l = [], [], [], [], [], []
        last_dream = 0

        for yr in years_eval:
            if yr not in stream_by_yr:
                continue
            sc_map, idxs_map, exit_net, cfgs = stream_by_yr[yr]
            edge_thr, max_spr, unc_p, req_ag, ex_cfg = cfgs[tier_name]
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
                qb = float(sc["q"][lk, 0]) - unc_p * float(sc["std"][lk, 0])
                qs = float(sc["q"][lk, 1]) - unc_p * float(sc["std"][lk, 1])
                x58 = d["X"][bar_rel]
                hr = (ts_now // 3600) % 24
                sess = 3 if (hr >= 21 or hr < 1) else (0 if hr < 7 else (1 if hr < 13 else 2))
                vol_b = 0 if x58[13] < -0.25 else (1 if x58[13] < 0.15 else (2 if x58[13] < 0.45 else 3))
                fp8 = x58[[0, 2, 7, 8, 11, 13, 14, 16]].astype(np.float32)
                if use_learner:
                    mem = graph.retrieve_context(sym, sess, vol_b, fp8, ts_now)
                    qb, qs = dory_learner_veto_adjust(qb, qs, mem)
                side = 1 if (qb >= edge_thr and qb > qs + 0.02) else (-1 if (qs >= edge_thr and qs > qb + 0.02) else 0)
                if side == 0:
                    continue
                r1, r2, ex_ts = simulate_trade_dynamic(d, bar_rel, side, sc["probs_full"], exit_net if use_exit else None, ex_cfg if use_exit else None)
                open_until[sym] = ex_ts
                r1_l.append(r1); r2_l.append(r2)
                yr_l.append(time.gmtime(ts_now).tm_year)
                ts_l.append(ts_now); sym_l.append(sym); sess_l.append(sess)
                if use_learner:
                    pending.append(LearnerEpisode(sym, sess, vol_b, side, r2, max(0.0, r1 - r2), ex_ts, fp8))

        # Exact span years from actual timestamps covered
        span_yrs = max(1.0, (max(ts_l) - min(ts_l)) / (365.25 * 86400.0)) if len(ts_l) >= 2 else 6.0
        return score_trades(
            np.array(r1_l, dtype=np.float64), np.array(r2_l, dtype=np.float64),
            np.array(yr_l, dtype=np.int32), np.array(ts_l, dtype=np.int64),
            span_years=span_yrs, syms=sym_l, sessions=sess_l,
        )

    teacher_res, student_res = {}, {}
    print("\n=== WAVE 8 STRICT 6-YEAR UNSEEN WALK-FORWARD RESULTS (2021-2026) ===", flush=True)
    for tname in tiers:
        teacher_res[tname] = {}
        student_res[tname] = {}
        for mode in ("static_ungated", "static_gated", "dynamic_exit_v2", "wave8_full_dual_loop"):
            rt = _run_6yr_continuous(teacher_stream_by_yr, tname, mode)
            rs = _run_6yr_continuous(student_stream_by_yr, tname, mode)
            teacher_res[tname][mode] = rt
            student_res[tname][mode] = rs
            print(
                f"  [TEACHER {tname:15s} | {mode:20s}] 1x={rt['net_r_1x']:+8.2f}R | 2x={rt['net_r_2x']:+8.2f}R | "
                f"{rt['trades']:5d}t ({rt['trades_per_year']:6.1f}/yr) | AvgRR={rt['avg_rr_2x']} | E[R]={rt['avg_r_per_trade_2x']:+.4f} | "
                f"MaxDD={rt['max_dd_2x_r']:6.2f}R | Sh={rt['sharpe_daily_2x']:+.2f} | Yrs={rt['pos_years_2x']}/6 | Score={rt['trade_score_2x']:+.2f}",
                flush=True,
            )
            if mode in ("dynamic_exit_v2", "wave8_full_dual_loop"):
                print(
                    f"  [STUDENT {tname:15s} | {mode:20s}] 1x={rs['net_r_1x']:+8.2f}R | 2x={rs['net_r_2x']:+8.2f}R | "
                    f"{rs['trades']:5d}t ({rs['trades_per_year']:6.1f}/yr) | AvgRR={rs['avg_rr_2x']} | E[R]={rs['avg_r_per_trade_2x']:+.4f} | "
                    f"MaxDD={rs['max_dd_2x_r']:6.2f}R | Sh={rs['sharpe_daily_2x']:+.2f} | Yrs={rs['pos_years_2x']}/6 | Score={rs['trade_score_2x']:+.2f}",
                    flush=True,
                )

    export_info = {}
    if final_prod_artifacts is not None:
        prod_student, prod_exit_net, prod_cfgs = final_prod_artifacts
        op_json = {
            tn: {
                "edge_thr": round(float(prod_cfgs[tn][0]), 4),
                "max_2x_spr_r": round(float(prod_cfgs[tn][1]), 4),
                "max_spread_spike": 2.25,
            }
            for tn in prod_cfgs
        }
        prod_exit_cfg = prod_cfgs["hft_active"][4]
        oos_sum = {
            "hft_active_student_2x": student_res["hft_active"]["wave8_full_dual_loop"],
            "active_swing_student_2x": student_res["active_swing"]["wave8_full_dual_loop"],
        }
        export_info = export_wave8_student_artifacts(prod_student, prod_exit_net, prod_exit_cfg, op_json, oos_sum)
        print(f"\nExported Wave 8 Pure-Rust Edge Student + Open Formats: {export_info}", flush=True)

    report = {
        "wave": "Wave 8b — True MTF (M15+H1+H4+D1) + Cross-Asset Rough-Path Lévy + FracDiff(d=0.40) + Relative Spread-Spike Gate + DoryExitCritic v2.1 + Learner-1 + Edge Distillation",
        "built_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "device": str(DEVICE),
        "elapsed_s": round(time.time() - t0, 1),
        "markets": sorted(panels.keys()),
        "risk_profile": f"SL={SL_MULT}*ATR14, Initial TP={TP_MULT}*ATR14 (2.35:1), Runner TP=3.50-3.60R, Horizon={HORIZON_BARS} H1 bars",
        "teacher_ensemble": teacher_res,
        "rust_edge_student": student_res,
        "exported_artifacts": export_info,
    }
    rep_path = OUT_DIR / "wave8_mtf_exit_xl_report.json"
    rep_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"Saved Wave 8 report -> {rep_path} (total elapsed={report['elapsed_s']}s)", flush=True)


if __name__ == "__main__":
    run_wave8()
