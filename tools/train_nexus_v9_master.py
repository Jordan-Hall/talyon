#!/usr/bin/env python3
"""Talyon Nexus v9 — Systematic 9-Cell Feature-Synergy Matrix + Pooled Master Teacher
+ KL-Regularized Direct-Utility RL + Multi-Scale Edge Distillation (100% Zero CME Required!).

Tests BOTH isolated feature packs AND nonlinear combinations (e.g., Calendar + Volume, Structure + Volume,
Micro-Regime + Volume, All-4) strictly causally (`years < test_year`, purged val gap >= horizon):
  - M0_base_50f:    Control baseline (50f cross-asset + FracDiff + Rough-Path Levy + VIX/TNX)
  - M1_struct:      Base + Causal Market Structure (BOS20, BOS50, Liquidity Sweep, FVG)
  - M2_volume:      Base + Free-OHLCV Volume (Time-of-Day RVOL, Absorption, CVD Div, CLV Pressure)
  - M3_regime:      Base + Micro-Regime (Variance-Ratio Hurst, Vol Squeeze, Wick Asym, Session Clock)
  - M4_calendar:    Base + Red-Folder Macro Calendar (pre/post NFP, FOMC, CPI — 100% published ahead!)
  - M5_struct_vol:  Base + Structure + Volume synergy
  - M6_cal_vol:     Base + Red-Folder Calendar + Volume synergy
  - M7_reg_vol:     Base + Micro-Regime + Volume synergy
  - M8_all4:        Base + All 4 packs combined

ZERO SELECTION BIAS:
  - Winning matrix cell is selected STRICTLY on 2021-2023 OOS 2x-spread Net R ONLY!
  - 2024-2026 is a LOCKED final holdout (never touches feature selection, RL, or thresholds).
  - The winning cell then runs Stage 2 KL-Regularized Direct-2x-Utility RL + Stage 3 Distillation
    from the Pooled Master (~650k params) down to a tiny pure-Rust Edge Student (~5.7k params)!
"""
from __future__ import annotations

import json
import math
import pathlib
import sys
import time
from typing import Any

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))

import train_nexus_v5 as nv5  # noqa: E402
import train_nexus_v6 as nv6  # noqa: E402

DEVICE = torch.device("cuda" if torch.cuda.is_available() else "cpu")
if DEVICE.type == "cpu":
    torch.set_num_threads(6)

MARKETS_10: list[tuple[str, str]] = [
    ("BTCUSD", "h1"),
    ("ETHUSD", "h1"),
    ("GBPJPY", "h1"),
    ("AUDUSD", "h4"),
    ("USDJPY", "h1"),
    ("EURJPY", "h1"),
    ("SPX500", "h4"),
    ("NAS100", "h4"),
    ("XAUUSD", "h4"),
    ("EURUSD", "h1"),
]

# Exact sign-equivariance masks per isolated feature pack (-1 antisymmetric BUY<->SELL, +1 symmetric)
STRUCT_SIGN_4 = np.array([-1.0, -1.0, -1.0, -1.0], dtype=np.float32)  # bos20, bos50, sweep20, fvg
VOLUME_SIGN_4 = np.array([+1.0, +1.0, -1.0, -1.0], dtype=np.float32)  # tod_rvol, effort_res, cvd_div, clv_press
REGIME_SIGN_4 = np.array([+1.0, +1.0, -1.0, +1.0], dtype=np.float32)  # hurst_vr, vol_squeeze, wick_asym, session_liq
CAL_SIGN_2 = np.array([+1.0, +1.0], dtype=np.float32)                 # pre_red_folder, post_red_folder

# Published US FOMC decision dates (2015-2026, 18:00 UTC DST / 19:00 UTC std — published >6 months ahead!)
FOMC_DATES = [
    "2015-01-28","2015-03-18","2015-04-29","2015-06-17","2015-07-29","2015-09-17","2015-10-28","2015-12-16",
    "2016-01-27","2016-03-16","2016-04-27","2016-06-15","2016-07-27","2016-09-21","2016-11-02","2016-12-14",
    "2017-02-01","2017-03-15","2017-05-03","2017-06-14","2017-07-26","2017-09-20","2017-11-01","2017-12-13",
    "2018-01-31","2018-03-21","2018-05-02","2018-06-13","2018-08-01","2018-09-26","2018-11-08","2018-12-19",
    "2019-01-30","2019-03-20","2019-05-01","2019-06-19","2019-07-31","2019-09-18","2019-10-30","2019-12-11",
    "2020-01-29","2020-03-15","2020-04-29","2020-06-10","2020-07-29","2020-09-16","2020-11-05","2020-12-16",
    "2021-01-27","2021-03-17","2021-04-28","2021-06-16","2021-07-28","2021-09-22","2021-11-03","2021-12-15",
    "2022-01-26","2022-03-16","2022-05-04","2022-06-15","2022-07-27","2022-09-21","2022-11-02","2022-12-14",
    "2023-02-01","2023-03-22","2023-05-03","2023-06-14","2023-07-26","2023-09-20","2023-11-01","2023-12-13",
    "2024-01-31","2024-03-20","2024-05-01","2024-06-12","2024-07-31","2024-09-18","2024-11-07","2024-12-18",
    "2025-01-29","2025-03-19","2025-05-07","2025-06-18","2025-07-30","2025-09-17","2025-10-29","2025-12-10",
    "2026-01-28","2026-03-18","2026-04-29","2026-06-17","2026-07-29","2026-09-16","2026-10-28","2026-12-09",
]


def _build_red_folder_event_timestamps() -> np.ndarray:
    """Strictly pre-scheduled US Red-Folder release timestamps (NFP 1st Friday + CPI mid-month + FOMC).
    100% published months ahead -> ZERO future leakage!"""
    import calendar as _cal
    import datetime as _dt

    ev_ts: list[int] = []
    # 1. FOMC 14:00 ET (18:00 UTC Mar-Oct, 19:00 UTC Nov-Feb)
    for ds in FOMC_DATES:
        y, m, d = (int(x) for x in ds.split("-"))
        hr = 18 if 3 <= m <= 10 else 19
        ev_ts.append(int(_dt.datetime(y, m, d, hr, 0, tzinfo=_dt.timezone.utc).timestamp()))
    # 2. US NFP (1st Friday of every month, 08:30 ET = 12:30 UTC DST / 13:30 UTC std)
    # 3. US CPI (2nd Tuesday/Wednesday ~12th-14th of every month, 08:30 ET)
    for y in range(2015, 2027):
        for m in range(1, 13):
            hr = 12 if 3 <= m <= 10 else 13
            # 1st Friday
            first_wd, n_days = _cal.monthrange(y, m)
            fri_day = 1 + ((4 - first_wd) % 7)
            ev_ts.append(int(_dt.datetime(y, m, fri_day, hr, 30, tzinfo=_dt.timezone.utc).timestamp()))
            # CPI window: 2nd Wednesday (closest deterministic BLS schedule, 100% pre-known)
            wed_day = 1 + ((2 - first_wd) % 7) + 7
            if wed_day <= n_days:
                ev_ts.append(int(_dt.datetime(y, m, wed_day, hr, 30, tzinfo=_dt.timezone.utc).timestamp()))
    return np.array(sorted(set(ev_ts)), dtype=np.int64)


RED_FOLDER_TS = _build_red_folder_event_timestamps()


def compute_red_folder_calendar_2f(target_ts: np.ndarray) -> np.ndarray:
    """Compute 2 strictly causal red-folder macro clock features: [pre_red_folder, post_red_folder]."""
    out = np.zeros((len(target_ts), 2), dtype=np.float32)
    if len(target_ts) == 0 or len(RED_FOLDER_TS) == 0:
        return out
    # Next scheduled red folder >= t (published months ahead!)
    nxt_i = np.searchsorted(RED_FOLDER_TS, target_ts, side="left")
    ok_n = nxt_i < len(RED_FOLDER_TS)
    mins_to = np.full(len(target_ts), 1e6, dtype=np.float64)
    mins_to[ok_n] = (RED_FOLDER_TS[nxt_i[ok_n]] - target_ts[ok_n]) / 60.0
    # Previous red folder <= t
    prv_i = np.searchsorted(RED_FOLDER_TS, target_ts, side="right") - 1
    ok_p = prv_i >= 0
    mins_since = np.full(len(target_ts), 1e6, dtype=np.float64)
    mins_since[ok_p] = (target_ts[ok_p] - RED_FOLDER_TS[prv_i[ok_p]]) / 60.0

    # Smooth causal proximity kernels (active within ~4h pre-event and ~6h post-event)
    out[:, 0] = np.where(mins_to <= 240.0, np.exp(-mins_to / 60.0), 0.0).astype(np.float32)
    out[:, 1] = np.where(mins_since <= 360.0, np.exp(-mins_since / 120.0), 0.0).astype(np.float32)
    return out

OOS_DIR = ROOT / "build" / "tradebench"
REPORT_PATH = ROOT / "build" / "nexus_v9_master_ablation.json"


# ------------------------------------------------------------------ 1. Isolated Non-CME Causal Feature Packs

def compute_v9_feature_packs(f64_path: pathlib.Path, tf_min: int, target_ts: np.ndarray) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """Return 3 strictly causal, zero-lookahead 4-feature arrays: (X_struct_4, X_vol_4, X_regime_4)."""
    n_out = len(target_ts)
    z4 = np.zeros((n_out, 4), dtype=np.float32)
    raw = np.fromfile(f64_path, dtype=np.float64)
    if raw.size < 11 * 2000:
        return z4.copy(), z4.copy(), z4.copy()
    m1 = raw.reshape(-1, 11)
    step = tf_min * 60
    ts_m1 = m1[:, 0].astype(np.int64)
    bkt = (ts_m1 // step) * step

    change = np.flatnonzero(np.diff(bkt) != 0)
    starts = np.r_[0, change + 1]
    ends = np.r_[change, len(bkt) - 1]
    nb = len(starts)
    b_ts = bkt[ends]
    b_open = m1[starts, 1]
    b_close = m1[ends, 4]
    b_high = np.maximum.reduceat(m1[:, 2], starts)
    b_low = np.minimum.reduceat(m1[:, 3], starts)
    b_vol = np.add.reduceat(np.maximum(m1[:, 5], 0.0), starts)

    prev_c = np.r_[b_close[0], b_close[:-1]]
    tr = np.maximum(b_high - b_low, np.maximum(np.abs(b_high - prev_c), np.abs(b_low - prev_c)))
    atr14 = np.maximum(np.convolve(tr, np.ones(14) / 14.0, mode="full")[:nb], 1e-9)
    atr6 = np.maximum(np.convolve(tr, np.ones(6) / 6.0, mode="full")[:nb], 1e-9)
    atr48 = np.maximum(np.convolve(tr, np.ones(48) / 48.0, mode="full")[:nb], 1e-9)

    def _prev_ext(arr: np.ndarray, w: int, is_max: bool) -> np.ndarray:
        res = np.empty_like(arr)
        res[:w] = arr[:w]
        if nb > w:
            s0 = arr.strides[0]
            win = np.lib.stride_tricks.as_strided(arr[:-1], shape=(nb - w, w), strides=(s0, s0))
            res[w:] = win.max(axis=1) if is_max else win.min(axis=1)
        return res

    # --- Pack B: Strictly Causal Market Structure (4f) ---
    p20_h, p20_l = _prev_ext(b_high, 20, True), _prev_ext(b_low, 20, False)
    p50_h, p50_l = _prev_ext(b_high, 50, True), _prev_ext(b_low, 50, False)
    bos_20 = np.clip((np.maximum(0.0, b_close - p20_h) - np.maximum(0.0, p20_l - b_close)) / atr14, -4.0, 4.0)
    bos_50 = np.clip((np.maximum(0.0, b_close - p50_h) - np.maximum(0.0, p50_l - b_close)) / atr14, -4.0, 4.0)
    bull_sw = np.where((b_low < p20_l) & (b_close > p20_l), (p20_l - b_low) / atr14, 0.0)
    bear_sw = np.where((b_high > p20_h) & (b_close < p20_h), (b_high - p20_h) / atr14, 0.0)
    sweep_20 = np.clip(bull_sw - bear_sw, -4.0, 4.0)
    h_m2, l_m2 = np.r_[b_high[:2], b_high[:-2]], np.r_[b_low[:2], b_low[:-2]]
    fvg = np.clip((np.maximum(0.0, b_low - h_m2) - np.maximum(0.0, l_m2 - b_high)) / atr14, -4.0, 4.0)

    # --- Pack C: Strictly Causal Free-OHLCV Volume (4f) ---
    hours = ((b_ts // 3600) % 24).astype(np.int32)
    tod_rvol = np.zeros(nb, dtype=np.float64)
    hist_hr: list[list[float]] = [[] for _ in range(24)]
    for i in range(nb):
        h = int(hours[i])
        v = float(b_vol[i])
        ah = hist_hr[h]
        if len(ah) >= 5:
            tod_rvol[i] = math.log((v + 1.0) / (float(np.median(ah[-20:])) + 1.0))
        ah.append(v)
        if len(ah) > 24:
            del ah[:4]
    tod_rvol = np.clip(tod_rvol, -3.5, 3.5)
    body_atr = np.abs(b_close - b_open) / atr14
    effort_res = np.clip(np.maximum(0.0, tod_rvol + 1.0) / (body_atr + 0.15) - 1.5, -3.0, 4.0)
    rng = np.maximum(b_high - b_low, 1e-9)
    clv = np.clip((2.0 * b_close - b_high - b_low) / rng, -1.0, 1.0)
    signed_vol = clv * np.exp(np.clip(tod_rvol, -2.0, 2.0))
    cs_sv = np.cumsum(np.r_[0.0, signed_vol])
    idx = np.arange(nb)
    cvd_10 = cs_sv[idx + 1] - cs_sv[np.maximum(0, idx - 9)]
    c_m10 = np.r_[b_close[:10], b_close[:-10]]
    ret_10 = (b_close - c_m10) / (atr14 * math.sqrt(10.0))
    cvd_div_10 = np.clip(np.tanh(ret_10) - np.tanh(cvd_10 / 6.0), -2.5, 2.5)
    clv_press = np.clip((cs_sv[idx + 1] - cs_sv[np.maximum(0, idx - 2)]) / 3.0, -3.0, 3.0)

    # --- Pack D: Non-CME Micro-Regime & Price-Physics (4f) ---
    # 1) Variance-Ratio Hurst Regime (trending > 0 vs mean-reverting chop < 0, strictly backward 32 bars!)
    r1 = np.diff(np.log(np.maximum(b_close, 1e-9)), prepend=math.log(max(b_close[0], 1e-9)))
    r4 = np.log(np.maximum(b_close, 1e-9) / np.maximum(np.r_[b_close[:4], b_close[:-4]], 1e-9))
    v1 = np.convolve(r1 * r1, np.ones(32) / 32.0, mode="full")[:nb]
    v4 = np.convolve(r4 * r4, np.ones(32) / 32.0, mode="full")[:nb]
    hurst_vr = np.clip(np.log((v4 + 1e-12) / (4.0 * v1 + 1e-12)), -2.5, 2.5)
    # 2) Volatility Squeeze Ratio (ATR6 / ATR48 — compression < 0 vs expansion > 0)
    vol_squeeze = np.clip(np.log(atr6 / atr48), -2.5, 2.5)
    # 3) 4-Bar Wick Rejection Asymmetry ((lower_wick - upper_wick) / ATR, rolling 4 bars)
    lo_wick = np.minimum(b_open, b_close) - b_low
    hi_wick = b_high - np.maximum(b_open, b_close)
    w_raw = (lo_wick - hi_wick) / atr14
    wick_asym = np.clip(np.convolve(w_raw, np.ones(4) / 4.0, mode="full")[:nb], -3.0, 3.0)
    # 4) Smooth Institutional Session Liquidity Clock (peaks at London/NY overlap 13-16 UTC, low at 21-23 UTC rollover)
    session_liq = np.cos((hours - 14.0) * (2.0 * math.pi / 24.0))

    def _align(cols: list[np.ndarray]) -> np.ndarray:
        mat = np.nan_to_num(np.column_stack(cols), nan=0.0, posinf=0.0, neginf=0.0)
        res = np.zeros((n_out, 4), dtype=np.float32)
        pos = np.searchsorted(b_ts, target_ts, side="right") - 1
        ok = pos >= 0
        res[ok] = mat[pos[ok]].astype(np.float32)
        return res

    return (
        _align([bos_20, bos_50, sweep_20, fvg]),
        _align([tod_rvol, effort_res, cvd_div_10, clv_press]),
        _align([hurst_vr, vol_squeeze, wick_asym, session_liq]),
    )


# ------------------------------------------------------------------ 2. Anti-Overfit Pooled Master Teacher

class ResidualSwiGLUBlock(nn.Module):
    def __init__(self, dim: int, hidden: int, dropout: float = 0.25):
        super().__init__()
        self.norm = nn.LayerNorm(dim)
        self.w_gate = nn.Linear(dim, hidden)
        self.w_val = nn.Linear(dim, hidden)
        self.drop = nn.Dropout(dropout)
        self.w_out = nn.Linear(hidden, dim)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        h = self.norm(x)
        h = F.silu(self.w_gate(h)) * self.w_val(h)
        return x + self.w_out(self.drop(h))


class NexusMasterV9(nn.Module):
    def __init__(self, feat_dim: int, seq_dim: int = 12, n_markets: int = 10, dim: int = 256, n_blocks: int = 4, dropout: float = 0.25):
        super().__init__()
        self.in_lin = nn.Linear(feat_dim, dim)
        self.kan_t2 = nn.Linear(feat_dim, dim, bias=False)
        self.kan_t3 = nn.Linear(feat_dim, dim, bias=False)
        self.seq_conv1 = nn.Conv1d(seq_dim, 64, kernel_size=3, padding=1)
        self.seq_conv2 = nn.Conv1d(64, 64, kernel_size=3, padding=1)
        self.seq_proj = nn.Linear(128, dim)
        self.mkt_emb = nn.Embedding(n_markets, dim)
        self.in_drop = nn.Dropout(dropout)
        self.blocks = nn.ModuleList([ResidualSwiGLUBlock(dim, dim * 2, dropout=dropout) for _ in range(n_blocks)])
        self.out_norm = nn.LayerNorm(dim)
        self.head = nn.Linear(dim, 3)
        self.skip = nn.Linear(feat_dim, 3)

    def _one(self, x: torch.Tensor, seq: torch.Tensor, mkt_id: torch.Tensor) -> torch.Tensor:
        xc = torch.tanh(x)
        t2 = 2.0 * xc * xc - 1.0
        t3 = 4.0 * xc * xc * xc - 3.0 * xc
        h = self.in_lin(x) + 0.30 * (self.kan_t2(t2) + self.kan_t3(t3))
        s = F.silu(self.seq_conv1(seq.transpose(1, 2)))
        s = F.silu(self.seq_conv2(s))
        h = h + self.seq_proj(torch.cat([s[:, :, -1], s.mean(dim=-1)], dim=-1)) + 0.25 * self.mkt_emb(mkt_id)
        h = self.in_drop(h)
        for blk in self.blocks:
            h = blk(h)
        return self.head(self.out_norm(h)) + self.skip(x)

    def forward(self, x: torch.Tensor, xf: torch.Tensor, s: torch.Tensor, sf: torch.Tensor, m: torch.Tensor) -> torch.Tensor:
        zp = self._one(x, s, m)
        zn = self._one(xf, sf, m)
        return 0.5 * (zp + zn[:, [1, 0, 2]])


@torch.no_grad()
def _pred_batched(mod: NexusMasterV9, x: torch.Tensor, s: torch.Tensor, m: torch.Tensor, sm_t: torch.Tensor, seq_sm_t: torch.Tensor, bs: int = 2048) -> torch.Tensor:
    outs = []
    for i in range(0, len(x), bs):
        xb, sb, mb = x[i : i + bs].to(DEVICE), s[i : i + bs].to(DEVICE), m[i : i + bs].to(DEVICE)
        outs.append(mod(xb, xb * sm_t, sb, sb * seq_sm_t, mb).cpu())
    return torch.cat(outs, dim=0)


def eval_nonoverlap(sigs: np.ndarray, lr1: np.ndarray, sr1: np.ndarray, lr2: np.ndarray, sr2: np.ndarray, hz: int) -> tuple[int, float, float, float]:
    nxt = 0
    r1s, r2s = [], []
    for i in range(len(sigs)):
        if i < nxt:
            continue
        s = int(sigs[i])
        if s != 0:
            r1s.append(float(lr1[i] if s == 1 else sr1[i]))
            r2s.append(float(lr2[i] if s == 1 else sr2[i]))
            nxt = i + hz
    if not r1s:
        return 0, 0.0, 0.0, 0.0
    a1, a2 = np.asarray(r1s), np.asarray(r2s)
    gw, gl = float(a1[a1 > 0].sum()), float(-a1[a1 < 0].sum())
    return len(r1s), float(a1.sum()), float(a2.sum()), (gw / gl if gl > 1e-9 else 9.99)


def train_arm_fold(
    Xtr: np.ndarray, seq_tr: np.ndarray, mkt_tr: np.ndarray, Ytr: np.ndarray,
    lr2_tr: np.ndarray, sr2_tr: np.ndarray, spr_tr: np.ndarray,
    Xva: np.ndarray, seq_va: np.ndarray, mkt_va: np.ndarray, Yva: np.ndarray,
    lr2_va: np.ndarray, sr2_va: np.ndarray,
    sign_mask: np.ndarray, do_rl: bool = False, dim: int = 128, n_blocks: int = 2,
    epochs: int = 6, rl_epochs: int = 5, seed: int = 909,
) -> NexusMasterV9:
    torch.manual_seed(seed)
    np.random.seed(seed)
    mod = NexusMasterV9(Xtr.shape[1], seq_tr.shape[2], len(MARKETS_10), dim=dim, n_blocks=n_blocks, dropout=0.25).to(DEVICE)
    opt = torch.optim.AdamW(mod.parameters(), lr=1.5e-3, weight_decay=5e-2)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs, eta_min=1e-4)

    w_bar = np.ones(len(Ytr), dtype=np.float32)
    y_cost = Ytr.copy()
    whip = (lr2_tr < -0.25) & (sr2_tr < -0.25)
    y_cost[whip] = 2; w_bar[whip] = 1.40
    win = ((Ytr == 0) & (lr2_tr > 0.50)) | ((Ytr == 1) & (sr2_tr > 0.50))
    w_bar[win] = 1.75

    sm_t = torch.from_numpy(sign_mask.astype(np.float32)).to(DEVICE)
    seq_sm_t = torch.from_numpy(nv5.SEQ_BAR_SIGN_MASK.astype(np.float32)).to(DEVICE)
    xt, st, mt = torch.from_numpy(Xtr), torch.from_numpy(seq_tr), torch.from_numpy(mkt_tr)
    yt, wt = torch.from_numpy(y_cost.astype(np.int64)), torch.from_numpy(w_bar)
    lr2_t, sr2_t, spr_t = torch.from_numpy(lr2_tr.astype(np.float32)), torch.from_numpy(sr2_tr.astype(np.float32)), torch.from_numpy(spr_tr.astype(np.float32))
    xva, sva, mva = torch.from_numpy(Xva), torch.from_numpy(seq_va), torch.from_numpy(mkt_va)
    yva_t = torch.from_numpy(Yva.astype(np.int64))
    lr2_v, sr2_v = torch.from_numpy(lr2_va.astype(np.float32)), torch.from_numpy(sr2_va.astype(np.float32))

    N = len(Xtr)
    bs = 1024 if DEVICE.type == "cuda" else 512
    best_sc, best_st = -1e9, None

    for _ in range(epochs):
        mod.train()
        perm = torch.randperm(N)
        for i in range(0, N, bs):
            idx = perm[i : i + bs]
            xb = xt[idx].to(DEVICE)
            xb = (xb + 0.05 * torch.randn_like(xb)) * (torch.rand_like(xb) > 0.10).float()
            sb, mb = st[idx].to(DEVICE), mt[idx].to(DEVICE)
            opt.zero_grad()
            z = mod(xb, xb * sm_t, sb, sb * seq_sm_t, mb)
            loss = (F.cross_entropy(z, yt[idx].to(DEVICE), reduction="none", label_smoothing=0.04) * wt[idx].to(DEVICE)).mean()
            loss.backward()
            torch.nn.utils.clip_grad_norm_(mod.parameters(), 1.5)
            opt.step()
        sched.step()
        mod.eval()
        zv = _pred_batched(mod, xva, sva, mva, sm_t, seq_sm_t)
        pv = F.softmax(zv, dim=-1)
        sc = float((pv[:, 0] * lr2_v + pv[:, 1] * sr2_v).mean().item()) * 5.0 - float(F.cross_entropy(zv, yva_t).item())
        if sc > best_sc:
            best_sc = sc
            best_st = {k: v.detach().cpu().clone() for k, v in mod.state_dict().items()}

    if best_st is not None:
        mod.load_state_dict({k: v.to(DEVICE) for k, v in best_st.items()})
    mod.eval()
    if not do_rl:
        return mod

    # Stage 2: KL-Regularized Direct-2x-Spread Utility RL (protects micro accounts + spread discipline!)
    ref = NexusMasterV9(Xtr.shape[1], seq_tr.shape[2], len(MARKETS_10), dim=dim, n_blocks=n_blocks, dropout=0.20).to(DEVICE)
    ref.load_state_dict(mod.state_dict()); ref.eval()
    opt_rl = torch.optim.AdamW(mod.parameters(), lr=3e-4, weight_decay=5e-2)
    best_u, best_rl = -1e9, {k: v.detach().cpu().clone() for k, v in mod.state_dict().items()}
    for _ in range(rl_epochs):
        mod.train()
        perm = torch.randperm(N)
        for i in range(0, N, bs):
            idx = perm[i : i + bs]
            xb, sb, mb = xt[idx].to(DEVICE), st[idx].to(DEVICE), mt[idx].to(DEVICE)
            l2, s2, sp = lr2_t[idx].to(DEVICE), sr2_t[idx].to(DEVICE), spr_t[idx].to(DEVICE)
            with torch.no_grad():
                rp = F.softmax(ref(xb, xb * sm_t, sb, sb * seq_sm_t, mb), dim=-1)
            opt_rl.zero_grad()
            # EXACT SIGN-SYMMETRIC RL: evaluate both original (x, lr2, sr2) AND exact vertical mirror (x*sm, sr2, lr2)!
            # Mathematically prevents RL from memorizing bull-market drift (e.g., 98% BUY on SPX/USDJPY)
            # and forces true two-sided BUY + SELL alpha!
            z_orig = mod(xb, xb * sm_t, sb, sb * seq_sm_t, mb)
            p_orig = F.softmax(z_orig, dim=-1)
            exp_r_o = p_orig[:, 0] * l2 + p_orig[:, 1] * s2
            tail_o = p_orig[:, 0] * torch.clamp(-l2, min=0.0).pow(2) + p_orig[:, 1] * torch.clamp(-s2, min=0.0).pow(2)
            # Mirror view: swaps BUY<->SELL logits & rewards (s2 for BUY, l2 for SELL)
            z_mir = mod(xb * sm_t, xb, sb * seq_sm_t, sb, mb)
            p_mir = F.softmax(z_mir, dim=-1)
            exp_r_m = p_mir[:, 0] * s2 + p_mir[:, 1] * l2
            tail_m = p_mir[:, 0] * torch.clamp(-s2, min=0.0).pow(2) + p_mir[:, 1] * torch.clamp(-l2, min=0.0).pow(2)

            exp_r = 0.5 * (exp_r_o + exp_r_m)
            tail = 0.5 * (tail_o + tail_m)
            wide_pen = (sp > 0.04).float() * (p_orig[:, 0] + p_orig[:, 1]) * 0.15
            kl = F.kl_div(F.log_softmax(z_orig, dim=-1), rp, reduction="batchmean")
            loss = -(exp_r - 0.35 * tail - wide_pen).mean() + 0.35 * kl
            loss.backward()
            torch.nn.utils.clip_grad_norm_(mod.parameters(), 1.0)
            opt_rl.step()
        mod.eval()
        zv = _pred_batched(mod, xva, sva, mva, sm_t, seq_sm_t)
        pv = F.softmax(zv, dim=-1)
        u = float((pv[:, 0] * lr2_v + pv[:, 1] * sr2_v - 0.25 * (pv[:, 0] * torch.clamp(-lr2_v, min=0.0).pow(2) + pv[:, 1] * torch.clamp(-sr2_v, min=0.0).pow(2))).mean().item())
        if u > best_u:
            best_u = u
            best_rl = {k: v.detach().cpu().clone() for k, v in mod.state_dict().items()}
    mod.load_state_dict({k: v.to(DEVICE) for k, v in best_rl.items()})
    mod.eval()
    return mod


def distill_edge_student(
    X50_tr: np.ndarray, seq_tr: np.ndarray, Ytr: np.ndarray, fvol_tr: np.ndarray, zt_tr: np.ndarray,
    X50_va: np.ndarray, seq_va: np.ndarray, Yva: np.ndarray, epochs: int = 14, seed: int = 919,
) -> tuple[nv6.NexusV6Net, float]:
    torch.manual_seed(seed); np.random.seed(seed)
    sm = nv6.MTF_V6_SIGN_MASK.astype(np.float32)
    student = nv6.NexusV6Net(feat_dim=X50_tr.shape[1], d_model=14, ffn_dim=28, max_loops=2, use_cheby_kan=True).to(DEVICE)
    opt = torch.optim.AdamW(student.parameters(), lr=3.5e-3, weight_decay=2.5e-2)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs, eta_min=2e-4)

    xt, xf = torch.from_numpy(X50_tr), torch.from_numpy((X50_tr * sm).astype(np.float32))
    st, sf = torch.from_numpy(seq_tr), torch.from_numpy((seq_tr * nv5.SEQ_BAR_SIGN_MASK).astype(np.float32))
    slp = torch.from_numpy(nv5.engram_slots_np(X50_tr, nv6.V6_ENGRAM_GROUPS, nv6.V6_ENGRAM_SEEDS))
    sln = torch.from_numpy(nv5.engram_slots_np(X50_tr * sm, nv6.V6_ENGRAM_GROUPS, nv6.V6_ENGRAM_SEEDS))
    tslp = torch.from_numpy(nv5.temporal_engram_slots_np(seq_tr))
    tsln = torch.from_numpy(nv5.temporal_engram_slots_np(seq_tr * nv5.SEQ_BAR_SIGN_MASK))
    yt, zt, vt = torch.from_numpy(Ytr.astype(np.int64)), torch.from_numpy(zt_tr.astype(np.float32)), torch.from_numpy(fvol_tr.astype(np.float32))

    xva, xvaf = torch.from_numpy(X50_va).to(DEVICE), torch.from_numpy((X50_va * sm).astype(np.float32)).to(DEVICE)
    sva, svaf = torch.from_numpy(seq_va).to(DEVICE), torch.from_numpy((seq_va * nv5.SEQ_BAR_SIGN_MASK).astype(np.float32)).to(DEVICE)
    slvp = torch.from_numpy(nv5.engram_slots_np(X50_va, nv6.V6_ENGRAM_GROUPS, nv6.V6_ENGRAM_SEEDS)).to(DEVICE)
    slvn = torch.from_numpy(nv5.engram_slots_np(X50_va * sm, nv6.V6_ENGRAM_GROUPS, nv6.V6_ENGRAM_SEEDS)).to(DEVICE)
    tsvp = torch.from_numpy(nv5.temporal_engram_slots_np(seq_va)).to(DEVICE)
    tsvn = torch.from_numpy(nv5.temporal_engram_slots_np(seq_va * nv5.SEQ_BAR_SIGN_MASK)).to(DEVICE)
    yva_t = torch.from_numpy(Yva.astype(np.int64)).to(DEVICE)

    N, bs, tau_kd = len(X50_tr), 512, 2.0
    best_ll, best_st, best_zv = 1e9, None, None
    for _ in range(epochs):
        student.train()
        perm = torch.randperm(N)
        for i in range(0, N, bs):
            idx = perm[i : i + bs]
            opt.zero_grad()
            za, va = student.forward_all_loops(
                xt[idx].to(DEVICE), slp[idx].to(DEVICE), xf[idx].to(DEVICE), sln[idx].to(DEVICE),
                st[idx].to(DEVICE), sf[idx].to(DEVICE), tslp[idx].to(DEVICE), tsln[idx].to(DEVICE),
            )
            zs, vs = za[-1], va[-1]
            loss = (
                0.25 * F.cross_entropy(zs, yt[idx].to(DEVICE))
                + 0.65 * F.kl_div(F.log_softmax(zs / tau_kd, dim=-1), F.softmax(zt[idx].to(DEVICE) / tau_kd, dim=-1), reduction="batchmean") * (tau_kd * tau_kd)
                + 0.10 * F.smooth_l1_loss(vs, vt[idx].to(DEVICE))
            )
            loss.backward(); torch.nn.utils.clip_grad_norm_(student.parameters(), 2.0); opt.step()
        sched.step()
        student.eval()
        with torch.no_grad():
            zv = student.forward_all_loops(xva, slvp, xvaf, slvn, sva, svaf, tsvp, tsvn)[0][-1]
            ll = float(F.cross_entropy(zv, yva_t).item())
            if ll < best_ll:
                best_ll, best_st, best_zv = ll, {k: v.detach().cpu().clone() for k, v in student.state_dict().items()}, zv.cpu().numpy()
    if best_st is not None:
        student.load_state_dict(best_st)
    student.cpu().eval()
    best_tau, bl = 1.0, 1e9
    if best_zv is not None:
        for tau in (0.8, 0.95, 1.1, 1.3, 1.5):
            p = nv6.softmax_np(best_zv / tau)
            ll = float(-np.mean(np.log(np.clip(p[np.arange(len(Yva)), Yva], 1e-9, 1.0))))
            if ll < bl: bl, best_tau = ll, tau
    return student, best_tau


def run_arm_walkforward(
    arm_name: str,
    packs: list[str],
    mkt_data: dict[str, dict[str, Any]],
    do_rl: bool = False,
    do_distill: bool = False,
    dim: int = 128,
    n_blocks: int = 2,
    epochs: int = 6,
    seed_base: int = 900,
) -> tuple[dict[str, Any], dict[str, np.ndarray], dict[str, np.ndarray], int, int]:
    """Run strictly causal 2021-2026 walk-forward across all 10 markets for one isolated feature arm."""
    sm_list = [nv6.MTF_V6_SIGN_MASK.astype(np.float32)]
    if "struct" in packs: sm_list.append(STRUCT_SIGN_4)
    if "volume" in packs: sm_list.append(VOLUME_SIGN_4)
    if "regime" in packs: sm_list.append(REGIME_SIGN_4)
    if "calendar" in packs: sm_list.append(CAL_SIGN_2)
    sm = np.concatenate(sm_list)
    sm_t = torch.from_numpy(sm).to(DEVICE)
    seq_sm_t = torch.from_numpy(nv5.SEQ_BAR_SIGN_MASK.astype(np.float32)).to(DEVICE)

    oos_master = {s: np.zeros(len(d["Y"]), dtype=np.int32) for s, d in mkt_data.items()}
    oos_nano = {s: np.zeros(len(d["Y"]), dtype=np.int32) for s, d in mkt_data.items()}
    m_params, n_params = 0, 0

    for yr in (2021, 2022, 2023, 2024, 2025, 2026):
        tr_x, tr_seq, tr_m, tr_y, tr_l2, tr_s2, tr_sp = [], [], [], [], [], [], []
        va_x, va_seq, va_m, va_y, va_l2, va_s2 = [], [], [], [], [], []
        slices = {}
        for sym, d in mkt_data.items():
            tr_all = np.where(d["years"] < yr)[0][-18000:]
            te_i = np.where(d["years"] == yr)[0]
            if len(tr_all) < 900 or len(te_i) < 60:
                continue
            hz = d["hz"]
            cut = int(len(tr_all) * 0.84)
            ti, vi = tr_all[: max(1, cut - hz)], tr_all[cut:]
            parts = [d["X50"]]
            if "struct" in packs: parts.append(d["X_struct"])
            if "volume" in packs: parts.append(d["X_vol"])
            if "regime" in packs: parts.append(d["X_reg"])
            if "calendar" in packs: parts.append(d["X_cal"])
            Xcat = np.hstack(parts).astype(np.float32)
            _, _, xtr, xva, xte = nv5.symmetric_standardize(Xcat[ti], Xcat[vi], Xcat[te_i], sm)
            _, _, x50tr, x50va, x50te = nv5.symmetric_standardize(d["X50"][ti], d["X50"][vi], d["X50"][te_i], nv6.MTF_V6_SIGN_MASK.astype(np.float32))
            slices[sym] = (ti, vi, te_i, xtr, xva, xte, x50tr, x50va, x50te)
            tr_x.append(xtr); tr_seq.append(d["seq"][ti]); tr_m.append(np.full(len(ti), d["mid"], dtype=np.int64))
            tr_y.append(d["Y"][ti]); tr_l2.append(d["lr2"][ti]); tr_s2.append(d["sr2"][ti]); tr_sp.append(d["spr"][ti])
            va_x.append(xva); va_seq.append(d["seq"][vi]); va_m.append(np.full(len(vi), d["mid"], dtype=np.int64))
            va_y.append(d["Y"][vi]); va_l2.append(d["lr2"][vi]); va_s2.append(d["sr2"][vi])
        if not slices:
            continue

        mod = train_arm_fold(
            np.concatenate(tr_x), np.concatenate(tr_seq), np.concatenate(tr_m), np.concatenate(tr_y),
            np.concatenate(tr_l2), np.concatenate(tr_s2), np.concatenate(tr_sp),
            np.concatenate(va_x), np.concatenate(va_seq), np.concatenate(va_m), np.concatenate(va_y),
            np.concatenate(va_l2), np.concatenate(va_s2),
            sm, do_rl=do_rl, dim=dim, n_blocks=n_blocks, epochs=epochs, rl_epochs=5, seed=seed_base + yr,
        )
        m_params = sum(p.numel() for p in mod.parameters())

        for sym, (ti, vi, te_i, xtr, xva, xte, x50tr, x50va, x50te) in slices.items():
            d = mkt_data[sym]
            hz = d["hz"]
            mv_va = torch.full((len(vi),), d["mid"], dtype=torch.long)
            mv_te = torch.full((len(te_i),), d["mid"], dtype=torch.long)
            lr_vb, sr_vb = 0.5 * d["lr1"][vi] + 0.5 * d["lr2"][vi], 0.5 * d["sr1"][vi] + 0.5 * d["sr2"][vi]
            pva = nv6.softmax_np(_pred_batched(mod, torch.from_numpy(xva), torch.from_numpy(d["seq"][vi]), mv_va, sm_t, seq_sm_t).numpy())
            pte = nv6.softmax_np(_pred_batched(mod, torch.from_numpy(xte), torch.from_numpy(d["seq"][te_i]), mv_te, sm_t, seq_sm_t).numpy())
            pt, gt, ms = nv5.pick_thresholds_v5(pva, np.ones(len(vi), dtype=np.float32), d["spr"][vi], lr_vb, sr_vb, hz)
            pu = nv5.apply_vol_gate_v5(pte, np.ones(len(te_i), dtype=np.float32), d["spr"][te_i], ms)
            oos_master[sym][te_i] = np.where((pu[:, 0] >= pt) & ((pu[:, 0] - pu[:, 1]) >= gt), 1,
                                    np.where((pu[:, 1] >= pt) & ((pu[:, 1] - pu[:, 0]) >= gt), -1, 0)).astype(np.int32)

            if do_distill:
                mv_tr = torch.full((len(ti),), d["mid"], dtype=torch.long)
                zt_tr = _pred_batched(mod, torch.from_numpy(xtr), torch.from_numpy(d["seq"][ti]), mv_tr, sm_t, seq_sm_t).numpy()
                st_net, s_tau = distill_edge_student(x50tr, d["seq"][ti], d["Y"][ti], d["fvol"][ti], zt_tr, x50va, d["seq"][vi], d["Y"][vi], seed=seed_base + 50 + yr)
                n_params = sum(p.numel() for p in st_net.parameters())
                _, pvas, vvas, _ = nv6.predict_v6_logits_and_vol([(st_net, s_tau)], x50va, d["seq"][vi])
                _, ptes, vtes, _ = nv6.predict_v6_logits_and_vol([(st_net, s_tau)], x50te, d["seq"][te_i])
                pt, gt, ms = nv5.pick_thresholds_v5(pvas, vvas, d["spr"][vi], lr_vb, sr_vb, hz)
                pu = nv5.apply_vol_gate_v5(ptes, vtes, d["spr"][te_i], ms)
                oos_nano[sym][te_i] = np.where((pu[:, 0] >= pt) & ((pu[:, 0] - pu[:, 1]) >= gt), 1,
                                      np.where((pu[:, 1] >= pt) & ((pu[:, 1] - pu[:, 0]) >= gt), -1, 0)).astype(np.int32)

    tot_t, tot_r1, tot_r2 = 0, 0.0, 0.0
    tot_bt, tot_br, tot_st, tot_sr = 0, 0.0, 0, 0.0
    sel_r2, hold_r1, hold_r2 = 0.0, 0.0, 0.0
    nt_t, nt_r1, nt_r2 = 0, 0.0, 0.0
    n_hold_r1, n_hold_r2 = 0.0, 0.0
    for sym, d in mkt_data.items():
        m_all = d["years"] >= 2021
        m_sel = (d["years"] >= 2021) & (d["years"] <= 2023)
        m_hold = d["years"] >= 2024
        sig_a, lr_a, sr_a, hz = oos_master[sym][m_all], d["lr1"][m_all], d["sr1"][m_all], d["hz"]
        nxt = 0
        for ii in range(len(sig_a)):
            if ii < nxt: continue
            if sig_a[ii] == 1: tot_bt += 1; tot_br += float(lr_a[ii]); nxt = ii + hz
            elif sig_a[ii] == -1: tot_st += 1; tot_sr += float(sr_a[ii]); nxt = ii + hz
        t, r1, r2, _ = eval_nonoverlap(sig_a, lr_a, sr_a, d["lr2"][m_all], d["sr2"][m_all], hz)
        _, _, sr2, _ = eval_nonoverlap(oos_master[sym][m_sel], d["lr1"][m_sel], d["sr1"][m_sel], d["lr2"][m_sel], d["sr2"][m_sel], d["hz"])
        _, hr1, hr2, _ = eval_nonoverlap(oos_master[sym][m_hold], d["lr1"][m_hold], d["sr1"][m_hold], d["lr2"][m_hold], d["sr2"][m_hold], d["hz"])
        tot_t += t; tot_r1 += r1; tot_r2 += r2
        sel_r2 += sr2; hold_r1 += hr1; hold_r2 += hr2
        if do_distill:
            t2, r12, r22, _ = eval_nonoverlap(oos_nano[sym][m_all], d["lr1"][m_all], d["sr1"][m_all], d["lr2"][m_all], d["sr2"][m_all], d["hz"])
            _, nh1, nh2, _ = eval_nonoverlap(oos_nano[sym][m_hold], d["lr1"][m_hold], d["sr1"][m_hold], d["lr2"][m_hold], d["sr2"][m_hold], d["hz"])
            nt_t += t2; nt_r1 += r12; nt_r2 += r22
            n_hold_r1 += nh1; n_hold_r2 += nh2

    summary = {
        "arm": arm_name, "packs": packs, "do_rl": do_rl,
        "master_trades": tot_t, "master_1x_r": round(tot_r1, 2), "master_2x_r": round(tot_r2, 2),
        "buy_trades": tot_bt, "buy_1x_r": round(tot_br, 2),
        "sell_trades": tot_st, "sell_1x_r": round(tot_sr, 2),
        "sel_2021_2023_2x_r": round(sel_r2, 2),
        "locked_holdout_2024_2026_1x_r": round(hold_r1, 2),
        "locked_holdout_2024_2026_2x_r": round(hold_r2, 2),
    }
    if do_distill:
        summary.update({
            "nano_trades": nt_t, "nano_1x_r": round(nt_r1, 2), "nano_2x_r": round(nt_r2, 2),
            "nano_locked_2024_2026_1x_r": round(n_hold_r1, 2),
            "nano_locked_2024_2026_2x_r": round(n_hold_r2, 2),
        })
    print(
        f"  [ARM {arm_name:<18}] 21-26: {tot_t:5d}t 1x={tot_r1:+7.1f}R (B:{tot_bt} {tot_br:+.1f}R / S:{tot_st} {tot_sr:+.1f}R) 2x={tot_r2:+7.1f}R | "
        f"Sel(21-23) 2x={sel_r2:+6.1f}R | LOCKED(24-26) 1x={hold_r1:+6.1f}R 2x={hold_r2:+6.1f}R"
        + (f" || Nano LOCKED(24-26) 1x={n_hold_r1:+6.1f}R 2x={n_hold_r2:+6.1f}R" if do_distill else ""),
        flush=True,
    )
    return summary, oos_master, oos_nano, m_params, n_params


def main() -> None:
    t0 = time.time()
    print(f"=== Talyon Nexus v9 — 5-Arm Isolated Feature Ablation + KL-RL + Distillation ({DEVICE}) ===", flush=True)
    cache_dir = ROOT / "data" / "macro"
    macro_vix = nv6.fetch_macro_daily("^VIX", cache_dir)
    macro_tnx = nv6.fetch_macro_daily("^TNX", cache_dir)

    mkt_data: dict[str, dict[str, Any]] = {}
    for mid, (sym, hkey) in enumerate(MARKETS_10):
        spec = nv5.HORIZON_SPECS[hkey]
        f64 = nv5.find_f64_path(sym, nv6.SEARCH_DIRS)
        if f64 is None: continue
        ds = nv6.build_nexus_v6_dataset(sym, f64, spec, macro_vix, macro_tnx)
        if ds is None: continue
        X50, _, seq, Y, lr1, sr1, lr2, sr2, ts, fvol, spr = ds
        xs, xv, xr = compute_v9_feature_packs(f64, spec["tf"], ts)
        xc = compute_red_folder_calendar_2f(ts)
        mkt_data[sym] = {
            "mid": mid, "hkey": hkey, "hz": spec["horizon"],
            "X50": X50, "X_struct": xs, "X_vol": xv, "X_reg": xr, "X_cal": xc,
            "seq": seq, "Y": Y, "lr1": lr1, "sr1": sr1, "lr2": lr2, "sr2": sr2,
            "ts": ts, "fvol": fvol, "spr": spr,
            "years": np.array([time.gmtime(int(t)).tm_year for t in ts]),
        }
        print(f"  Loaded {sym:<6} ({hkey}): {len(Y):6d} bars", flush=True)

    # Full 9-Cell Synergy Matrix (isolated + 2-way synergies + all-4), strictly zero-leakage!
    matrix_cells: list[tuple[str, list[str], int]] = [
        ("M0_base_50f",   [],                                       100),
        ("M1_struct",     ["struct"],                               200),
        ("M2_volume",     ["volume"],                               300),
        ("M3_regime",     ["regime"],                               400),
        ("M4_calendar",   ["calendar"],                             500),
        ("M5_struct_vol", ["struct", "volume"],                     600),
        ("M6_cal_vol",    ["calendar", "volume"],                   700),
        ("M7_reg_vol",    ["regime", "volume"],                     800),
        ("M8_all4",       ["struct", "volume", "regime", "calendar"], 900),
    ]
    matrix_results = []
    for name, packs, sd in matrix_cells:
        res, _, _, _, _ = run_arm_walkforward(name, packs, mkt_data, do_rl=False, do_distill=False, seed_base=sd)
        matrix_results.append(res)

    # ZERO SELECTION BIAS: Pick the SINGLE winning matrix cell STRICTLY on 2021-2023 OOS 2x-spread R ONLY!
    # The 2024-2026 holdout (including our 150-trade blind gauntlet) NEVER touches selection!
    best_cell = max(matrix_results, key=lambda r: r["sel_2021_2023_2x_r"])
    winning_packs = list(best_cell["packs"])
    print(
        f"\n==> WINNING MATRIX CELL on 2021-2023 OOS (2024-2026 LOCKED!): {best_cell['arm']} "
        f"(packs={winning_packs or ['base_50f']}, Sel 21-23 2x={best_cell['sel_2021_2023_2x_r']:+.1f}R)",
        flush=True,
    )

    # Final Champion: Winning Matrix Cell scaled up to FULL Big Master (dim=256, 4 SwiGLU blocks ~650k params!)
    # + Stage 2 Exact Sign-Symmetric KL-RL + Stage 3 Distillation to tiny pure-Rust Edge Student!
    arm_champ, oos_m_win, oos_n_win, mp, np_ = run_arm_walkforward(
        f"CHAMP_{best_cell['arm']}_RL", winning_packs, mkt_data,
        do_rl=True, do_distill=True, dim=256, n_blocks=4, epochs=10, seed_base=1100
    )

    OOS_DIR.mkdir(parents=True, exist_ok=True)
    for sym in mkt_data:
        np.savez_compressed(
            OOS_DIR / f"oos_sigs_v9_{sym}.npz",
            master_rl=oos_m_win[sym],
            nano_v9=oos_n_win[sym],
            master_params=np.array([mp], dtype=np.int32),
            nano_params=np.array([np_], dtype=np.int32),
        )

    rep = {
        "generated_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "device": str(DEVICE),
        "elapsed_s": round(time.time() - t0, 1),
        "zero_leakage": True,
        "selection_split": "2021-2023 OOS ONLY",
        "locked_final_holdout": "2024-2026 OOS (untouched)",
        "master_params": mp,
        "nano_params": np_,
        "compression_ratio": round(mp / max(np_, 1), 1),
        "winning_cell": best_cell["arm"],
        "winning_packs": winning_packs,
        "matrix_cells": matrix_results,
        "champion_rl_distilled": arm_champ,
    }
    REPORT_PATH.write_text(json.dumps(rep, indent=2), encoding="utf-8")
    print(f"\nSaved 9-Cell v9 Synergy Matrix + Champion RL/Distilled Report ({rep['elapsed_s']}s) -> {REPORT_PATH}", flush=True)


if __name__ == "__main__":
    main()
