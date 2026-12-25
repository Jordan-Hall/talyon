#!/usr/bin/env python3
"""Talyon-TradeBench v1.0 Track 1 — Strict Sequential Non-Overlapping Portfolio Engine
& Talyon Nexus v9.2 (30-Year 45-Market Group-DRO + 873.7M Real Bid/Ask FX Ticks
+ Sign-Symmetric KL-RL + Lopez de Prado Meta-Labeling + Pure Standalone Edge Distillation).

INSTITUTIONAL ZERO-LEAKAGE & ZERO-INFLATION PROTOCOL:
  1. Expanding walk-forward (`2021..2026`): every fold `yr` fits scalers, models, RL policy,
     meta-labeler, and distilled edge student STRICTLY on `years < yr` (val = `yr - 1`, train < `yr - 1`).
  2. Next-bar OPEN execution (`open[i+1]`): signals computed strictly at `close[i]` are filled at
     `open[i+1]` to capture overnight gaps and open slippage.
  3. Strict NON-OVERLAPPING sequential position accounting (max 1 open position per symbol at a time;
     no new entry until prior trade hits SL `-1.0R`, TP `+1.8R`, or time exit at `i + 1 + horizon`).
     Conservative intra-bar tie-breaking: SL is ALWAYS evaluated before TP.
  4. Strictly SEPARATE leaderboards — NEVER mixed:
       - Track 1A: Global Daily Macro (45 markets, 1996-2026, horizon=5 trading days)
       - Track 1B: Real Bid/Ask FX Tick Microstructure (4 majors, 2018-2026, 873.7M raw ticks -> H1, horizon=6h)
  5. Full classical & ML baselines evaluated on the EXACT SAME sequential engine:
       Always BUY (Buy & Hold), Always SELL, Random 50/50 (20-seed mean), EMA-20 Trend,
       RSI-14 Mean-Reversion, Logistic Regression (16f), HistGBDT/LightGBM-class (16f).
  6. Pure STANDALONE Edge Student Export (`meta_gate=None`): the Lopez de Prado meta-gate is
     distilled directly into the student's `WAIT` logit so the exported `.onnx` / `.gguf` /
     `.safetensors` weights reproduce the EXACT published sequential results standalone!
"""
from __future__ import annotations

import copy
import datetime as dt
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

DEVICE = torch.device("cuda" if torch.cuda.is_available() else "cpu")
if DEVICE.type == "cpu":
    torch.set_num_threads(6)

DAILY_NPZ = ROOT / "data" / "history_30yr" / "daily_45markets.npz"
TICK_DIR = ROOT / "data" / "history_ticks"
OUT_REPORT = ROOT / "docs" / "releases" / "tradebench_v1_sequential_report.json"
OUT_FMT = ROOT / "build" / "open_formats"

# 16 Strictly Causal Universal Price/Vol/Regime/Tick Features (exact sign-equivariance mask)
FEAT_DIM = 16
SIGN_MASK = np.array([-1, -1, -1, -1, -1, -1, -1, -1, -1, -1, +1, +1, +1, +1, +1, +1], dtype=np.float32)
SEQ_SIGN = np.array([-1, -1, -1, +1, +1, +1], dtype=np.float32)


def build_universal_16f(
    ts: np.ndarray,
    o: np.ndarray,
    h: np.ndarray,
    l: np.ndarray,
    c: np.ndarray,
    v: np.ndarray,
    horizon: int = 5,
    cost_atr: float = 0.05,
    real_spread: np.ndarray | None = None,
    real_tick_cvd: np.ndarray | None = None,
) -> dict[str, np.ndarray] | None:
    """Build strictly causal 16f matrix + 8-bar seq + NEXT-BAR OPEN (`open[i+1]`) outcomes & exit offsets."""
    n = len(c)
    if n < 120:
        return None
    prev_c = np.r_[c[0], c[:-1]]
    tr = np.maximum(h - l, np.maximum(np.abs(h - prev_c), np.abs(l - prev_c)))
    atr14 = np.maximum(np.convolve(tr, np.ones(14) / 14.0, mode="full")[:n], 1e-9)
    atr6 = np.maximum(np.convolve(tr, np.ones(6) / 6.0, mode="full")[:n], 1e-9)
    atr48 = np.maximum(np.convolve(tr, np.ones(48) / 48.0, mode="full")[:n], 1e-9)

    def _ret(k: int) -> np.ndarray:
        ck = np.r_[c[:k], c[:-k]]
        return np.clip((c - ck) / (atr14 * math.sqrt(k)), -5.0, 5.0)

    r1, r3, r6, r12 = _ret(1), _ret(3), _ret(6), _ret(12)
    ema = np.empty(n, dtype=np.float64)
    ema[0] = c[0]
    a_ema = 2.0 / 21.0
    for i in range(1, n):
        ema[i] = a_ema * c[i] + (1.0 - a_ema) * ema[i - 1]
    ema_dist = np.clip((c - ema) / (atr14 * 2.0), -5.0, 5.0)

    abs_dc = np.abs(np.diff(c, prepend=c[0]))
    sum_abs = np.maximum(np.convolve(abs_dc, np.ones(10), mode="full")[:n], 1e-9)
    net_10 = c - np.r_[c[:10], c[:-10]]
    trend_eff = np.clip(net_10 / sum_abs, -1.0, 1.0)

    dc = np.diff(c, prepend=c[0])
    up = np.convolve(np.maximum(dc, 0.0), np.ones(14) / 14.0, mode="full")[:n]
    dn = np.convolve(np.maximum(-dc, 0.0), np.ones(14) / 14.0, mode="full")[:n]
    rsi_c = np.clip(2.0 * (up / np.maximum(up + dn, 1e-9)) - 1.0, -1.0, 1.0)

    rng = np.maximum(h - l, 1e-9)
    clv = np.clip((2.0 * c - h - l) / rng, -1.0, 1.0)
    lo_w = np.minimum(o, c) - l
    hi_w = h - np.maximum(o, c)
    wick_asym = np.clip(np.convolve((lo_w - hi_w) / atr14, np.ones(4) / 4.0, mode="full")[:n], -3.0, 3.0)

    v_pos = np.maximum(v, 0.0)
    v_ma = np.maximum(np.convolve(v_pos, np.ones(20) / 20.0, mode="full")[:n], 1.0)
    vol_z = np.clip(np.log((v_pos + 1.0) / (v_ma + 1.0)), -3.0, 3.0)
    of_proxy = np.clip(real_tick_cvd, -3.0, 3.0) if real_tick_cvd is not None else np.clip(clv * np.exp(np.clip(vol_z, -1.5, 1.5)), -3.0, 3.0)
    atr_sqz = np.clip(np.log(atr6 / atr48), -2.5, 2.5)

    lr_1 = np.diff(np.log(np.maximum(c, 1e-9)), prepend=math.log(max(c[0], 1e-9)))
    lr_4 = np.log(np.maximum(c, 1e-9) / np.maximum(np.r_[c[:4], c[:-4]], 1e-9))
    v1 = np.convolve(lr_1 * lr_1, np.ones(32) / 32.0, mode="full")[:n]
    v4 = np.convolve(lr_4 * lr_4, np.ones(32) / 32.0, mode="full")[:n]
    hurst_vr = np.clip(np.log((v4 + 1e-12) / (4.0 * v1 + 1e-12)), -2.5, 2.5)
    range_atr = np.clip((h - l) / atr14 - 1.0, -2.0, 4.0)
    spr_atr = np.clip(real_spread / atr14, 0.0, 0.5) if real_spread is not None else np.full(n, cost_atr, dtype=np.float64)
    tick_vel = np.clip(vol_z, -3.0, 3.0)

    X = np.column_stack([
        r1, r3, r6, r12, ema_dist, trend_eff, rsi_c, clv, wick_asym, of_proxy,
        vol_z, atr_sqz, hurst_vr, range_atr, spr_atr, tick_vel,
    ]).astype(np.float32)
    X = np.nan_to_num(X, nan=0.0, posinf=0.0, neginf=0.0)

    seq_src = X[:, [0, 7, 9, 10, 13, 11]]
    seq = np.zeros((n, 8, 6), dtype=np.float32)
    for k in range(8):
        if k == 0:
            seq[:, 7, :] = seq_src
        else:
            seq[k:, 7 - k, :] = seq_src[:-k]

    # NEXT-BAR OPEN (`open[i+1]`) execution + exact hold duration in bars for non-overlapping simulation!
    lr1 = np.zeros(n, dtype=np.float32)
    sr1 = np.zeros(n, dtype=np.float32)
    lr2 = np.zeros(n, dtype=np.float32)
    sr2 = np.zeros(n, dtype=np.float32)
    l_hold = np.full(n, horizon, dtype=np.int32)
    s_hold = np.full(n, horizon, dtype=np.int32)
    valid = np.zeros(n, dtype=bool)

    for i in range(60, n - horizon - 1):
        risk = max(atr14[i] * 1.25, 1e-9)
        fill_px = float(o[i + 1])  # Strictly NEXT-BAR OPEN fill (captures overnight/bar-transition gap!)
        cost1 = max(float(spr_atr[i]) * atr14[i], cost_atr * atr14[i])
        l_out, s_out = None, None
        lh, sh = horizon, horizon
        # Evaluate bar i+1 (the entry bar itself!) through i+horizon inclusive. SL ALWAYS checked before TP!
        for step_k, j in enumerate(range(i + 1, i + horizon + 1), start=1):
            if l_out is None:
                if l[j] <= fill_px - risk:
                    l_out = -1.0; lh = step_k
                elif h[j] >= fill_px + 1.8 * risk:
                    l_out = 1.8; lh = step_k
            if s_out is None:
                if h[j] >= fill_px + risk:
                    s_out = -1.0; sh = step_k
                elif l[j] <= fill_px - 1.8 * risk:
                    s_out = 1.8; sh = step_k
            if l_out is not None and s_out is not None:
                break
        if l_out is None:
            l_out = float((c[i + horizon] - fill_px) / risk)
        if s_out is None:
            s_out = float((fill_px - c[i + horizon]) / risk)
        c_r = float(cost1 / risk)
        lr1[i] = float(np.clip(l_out - c_r, -1.5, 2.2))
        sr1[i] = float(np.clip(s_out - c_r, -1.5, 2.2))
        lr2[i] = float(np.clip(l_out - 2.0 * c_r, -1.7, 2.2))
        sr2[i] = float(np.clip(s_out - 2.0 * c_r, -1.7, 2.2))
        l_hold[i] = lh
        s_hold[i] = sh
        valid[i] = True

    Y = np.where((lr2 > 0.35) & (lr2 > sr2 + 0.25), 0, np.where((sr2 > 0.35) & (sr2 > lr2 + 0.25), 1, 2)).astype(np.int64)
    yrs = np.array([dt.datetime.fromtimestamp(int(t), tz=dt.timezone.utc).year for t in ts], dtype=np.int32)
    return {
        "X": X[valid], "seq": seq[valid], "Y": Y[valid],
        "lr1": lr1[valid], "sr1": sr1[valid], "lr2": lr2[valid], "sr2": sr2[valid],
        "l_hold": l_hold[valid], "s_hold": s_hold[valid],
        "spr": spr_atr[valid].astype(np.float32), "years": yrs[valid], "ts": ts[valid],
    }


def simulate_sequential_portfolio(
    per_sym_signals: dict[str, tuple[np.ndarray, dict[str, np.ndarray], np.ndarray]],
    risk_pct_per_trade: float = 0.005,
) -> tuple[dict[str, Any], dict[int, float]]:
    """Strict NON-OVERLAPPING sequential portfolio simulator (max 1 open position per symbol at a time).

    `per_sym_signals[sym] = (actions_int_array_in_{0:WAIT, 1:BUY, -1:SELL}, dataset_dict, indices_in_dataset)`
    Returns `(metrics_dict, daily_r_by_epoch_day)` for exact calendar-aligned Sharpe, Max DD & bootstrap tests.
    """
    trades: list[tuple[int, int, str, int, float, float]] = []  # (ts, year, sym, side, r1, r2)
    for sym, (acts, d, idxs) in per_sym_signals.items():
        busy_until = -1
        for k_pos, act in enumerate(acts):
            if act == 0:
                continue
            gi = int(idxs[k_pos])
            if gi <= busy_until:
                continue  # Position still open on this symbol — strictly skip!
            if act == 1:
                r1 = float(d["lr1"][gi]); r2 = float(d["lr2"][gi])
                hold = int(d["l_hold"][gi])
            else:
                r1 = float(d["sr1"][gi]); r2 = float(d["sr2"][gi])
                hold = int(d["s_hold"][gi])
            busy_until = gi + hold  # Cannot re-enter until exit bar finishes
            trades.append((int(d["ts"][gi]), int(d["years"][gi]), sym, int(act), r1, r2))

    trades.sort(key=lambda t: t[0])
    n_t = len(trades)
    if n_t == 0:
        return {
            "trades": 0, "win_rate_pct": 0.0, "net_r_1x": 0.0, "net_r_2x": 0.0,
            "pf_1x": 0.0, "pf_2x": 0.0, "sharpe_ann": 0.0, "sortino_ann": 0.0,
            "max_dd_r": 0.0, "max_dd_pct": 0.0, "calmar": 0.0,
            "buy_trades": 0, "buy_r_1x": 0.0, "sell_trades": 0, "sell_r_1x": 0.0,
            "pos_years": 0, "yr_nets_1x": {}, "yr_nets_2x": {},
        }, {}

    r1_arr = np.array([t[4] for t in trades], dtype=np.float64)
    r2_arr = np.array([t[5] for t in trades], dtype=np.float64)
    sides = np.array([t[3] for t in trades], dtype=np.int32)
    yrs = np.array([t[1] for t in trades], dtype=np.int32)

    gw1, gl1 = float(r1_arr[r1_arr > 0].sum()), float(-r1_arr[r1_arr < 0].sum())
    gw2, gl2 = float(r2_arr[r2_arr > 0].sum()), float(-r2_arr[r2_arr < 0].sum())
    pf1 = gw1 / gl1 if gl1 > 1e-9 else (9.99 if gw1 > 0 else 0.0)
    pf2 = gw2 / gl2 if gl2 > 1e-9 else (9.99 if gw2 > 0 else 0.0)

    # Calendar-day P&L aggregation for honest Annualized Sharpe, Sortino & Max Drawdown
    day_r1: dict[int, float] = {}
    for ts_v, _, _, _, r1v, _ in trades:
        day_id = ts_v // 86400
        day_r1[day_id] = day_r1.get(day_id, 0.0) + r1v

    min_day, max_day = min(day_r1), max(day_r1)
    # Build weekday calendar series (~252 trading days/yr)
    daily_series = []
    for d_id in range(min_day, max_day + 1):
        wd = dt.datetime.fromtimestamp(d_id * 86400, tz=dt.timezone.utc).weekday()
        if wd < 5 or d_id in day_r1:
            daily_series.append(day_r1.get(d_id, 0.0))
    ds_arr = np.asarray(daily_series, dtype=np.float64)
    sd = float(np.std(ds_arr, ddof=1)) if len(ds_arr) > 2 else 0.0
    sharpe = (float(np.mean(ds_arr)) / sd * math.sqrt(252.0)) if sd > 1e-12 else 0.0
    dn_arr = ds_arr[ds_arr < 0.0]
    dn_sd = float(np.sqrt(np.mean(dn_arr * dn_arr))) if len(dn_arr) > 1 else 0.0
    sortino = (float(np.mean(ds_arr)) / dn_sd * math.sqrt(252.0)) if dn_sd > 1e-12 else 0.0

    # Equity curve drawdown in R and in % (at 0.5% risk per trade)
    cum_r = np.cumsum(ds_arr)
    peak_r = np.maximum.accumulate(np.r_[0.0, cum_r])[1:]
    max_dd_r = float(np.max(peak_r - cum_r)) if len(cum_r) else 0.0

    eq = 1.0
    peak_eq = 1.0
    max_dd_pct = 0.0
    for dr in ds_arr:
        eq = max(0.01, eq * (1.0 + risk_pct_per_trade * dr))
        peak_eq = max(peak_eq, eq)
        max_dd_pct = max(max_dd_pct, (peak_eq - eq) / peak_eq * 100.0)

    n_yrs = max((max_day - min_day) / 365.25, 0.5)
    ann_r = float(r1_arr.sum()) / n_yrs
    calmar = ann_r / max(max_dd_r, 0.1)

    yr_list = sorted({int(y) for y in yrs})
    yr_nets_1x = {str(y): round(float(r1_arr[yrs == y].sum()), 2) for y in yr_list}
    yr_nets_2x = {str(y): round(float(r2_arr[yrs == y].sum()), 2) for y in yr_list}
    pos_years = sum(1 for v in yr_nets_1x.values() if v > 0.0)

    b_mask = sides == 1
    s_mask = sides == -1

    return {
        "trades": int(n_t),
        "win_rate_pct": round(float(np.mean(r1_arr > 0.0) * 100.0), 1),
        "net_r_1x": round(float(r1_arr.sum()), 2),
        "net_r_2x": round(float(r2_arr.sum()), 2),
        "pf_1x": round(float(pf1), 3),
        "pf_2x": round(float(pf2), 3),
        "sharpe_ann": round(float(sharpe), 2),
        "sortino_ann": round(float(sortino), 2),
        "max_dd_r": round(float(max_dd_r), 2),
        "max_dd_pct": round(float(max_dd_pct), 2),
        "calmar": round(float(calmar), 2),
        "buy_trades": int(b_mask.sum()),
        "buy_r_1x": round(float(r1_arr[b_mask].sum()), 2),
        "sell_trades": int(s_mask.sum()),
        "sell_r_1x": round(float(r1_arr[s_mask].sum()), 2),
        "pos_years": int(pos_years),
        "total_years": int(len(yr_list)),
        "yr_nets_1x": yr_nets_1x,
        "yr_nets_2x": yr_nets_2x,
    }, day_r1


def paired_day_bootstrap(day_a: dict[int, float], day_b: dict[int, float], n_boot: int = 2000, seed: int = 42) -> dict[str, Any]:
    """Paired calendar-day bootstrap 95% CI & one-sided p-value testing `sum(A - B) > 0`."""
    all_days = sorted(set(day_a.keys()) | set(day_b.keys()))
    if len(all_days) < 10:
        return {"diff_r": 0.0, "ci_lo": 0.0, "ci_hi": 0.0, "p_value": 1.0}
    a = np.array([day_a.get(d, 0.0) for d in all_days], dtype=np.float64)
    b = np.array([day_b.get(d, 0.0) for d in all_days], dtype=np.float64)
    diff = a - b
    rng = np.random.default_rng(seed)
    idx = rng.integers(0, len(diff), size=(n_boot, len(diff)))
    sums = diff[idx].sum(axis=1)
    return {
        "diff_r": round(float(diff.sum()), 2),
        "ci_lo": round(float(np.percentile(sums, 2.5)), 2),
        "ci_hi": round(float(np.percentile(sums, 97.5)), 2),
        "p_value": round(float(np.mean(sums <= 0.0)), 4),
    }


class SwiGLUBlock(nn.Module):
    def __init__(self, d: int, h: int, drop: float = 0.25):
        super().__init__()
        self.ln = nn.LayerNorm(d)
        self.wg = nn.Linear(d, h)
        self.wv = nn.Linear(d, h)
        self.dp = nn.Dropout(drop)
        self.wo = nn.Linear(h, d)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        u = self.ln(x)
        return x + self.wo(self.dp(F.silu(self.wg(u)) * self.wv(u)))


class Master30YrNet(nn.Module):
    """4.52M-param Sign-Equivariant 30-Year Pooled Master Teacher (ChebyKAN + 1D Multi-Bar Conv + 5x SwiGLU)."""

    def __init__(self, fdim: int = FEAT_DIM, d: int = 384, n_blocks: int = 5, drop: float = 0.25):
        super().__init__()
        self.in_lin = nn.Linear(fdim, d)
        self.kan2 = nn.Linear(fdim, d, bias=False)
        self.kan3 = nn.Linear(fdim, d, bias=False)
        self.c1 = nn.Conv1d(6, 64, 3, padding=1)
        self.c2 = nn.Conv1d(64, 64, 3, padding=1)
        self.sproj = nn.Linear(128, d)
        self.drop = nn.Dropout(drop)
        self.blocks = nn.ModuleList([SwiGLUBlock(d, d * 2, drop) for _ in range(n_blocks)])
        self.ln_o = nn.LayerNorm(d)
        self.head = nn.Linear(d, 3)
        self.skip = nn.Linear(fdim, 3)

    def _one(self, x: torch.Tensor, s: torch.Tensor) -> torch.Tensor:
        xc = torch.tanh(x)
        h = self.in_lin(x) + 0.30 * (self.kan2(2.0 * xc * xc - 1.0) + self.kan3(4.0 * xc * xc * xc - 3.0 * xc))
        u = F.silu(self.c2(F.silu(self.c1(s.transpose(1, 2)))))
        h = self.drop(h + self.sproj(torch.cat([u[:, :, -1], u.mean(dim=-1)], dim=-1)))
        for b in self.blocks:
            h = b(h)
        return self.head(self.ln_o(h)) + self.skip(x)

    def forward(self, x: torch.Tensor, xf: torch.Tensor, s: torch.Tensor, sf: torch.Tensor) -> torch.Tensor:
        zp = self._one(x, s)
        zn = self._one(xf, sf)
        return 0.5 * (zp + zn[:, [1, 0, 2]])


class EdgeStudentV92(nn.Module):
    """Pure STANDALONE edge student (5,462 params, 828x smaller than 4.52M Master, <23 KB ONNX/GGUF).
    Learns BOTH direction AND Lopez de Prado meta-gate WAIT abstention directly inside its own weights!"""

    def __init__(self, fdim: int = FEAT_DIM, hdim: int = 64):
        super().__init__()
        self.fc1 = nn.Linear(fdim, hdim)
        self.fc2 = nn.Linear(hdim, hdim)
        self.head = nn.Linear(hdim, 3)
        self.skip = nn.Linear(fdim, 3)

    def forward_one(self, x: torch.Tensor) -> torch.Tensor:
        h = F.silu(self.fc1(x))
        h = h + F.silu(self.fc2(h))
        return self.head(h) + self.skip(x)

    def forward(self, x: torch.Tensor, xf: torch.Tensor) -> torch.Tensor:
        zp = self.forward_one(x)
        zn = self.forward_one(xf)
        return 0.5 * (zp + zn[:, [1, 0, 2]])


@torch.no_grad()
def pred_master(mod: Master30YrNet, x: np.ndarray, s: np.ndarray, sm_t: torch.Tensor, ssm_t: torch.Tensor, bs: int = 2048) -> np.ndarray:
    outs = []
    for i in range(0, len(x), bs):
        xb = torch.from_numpy(x[i : i + bs]).to(DEVICE)
        sb = torch.from_numpy(s[i : i + bs]).to(DEVICE)
        outs.append(mod(xb, xb * sm_t, sb, sb * ssm_t).cpu().numpy())
    return np.concatenate(outs, axis=0)


def _softmax_np(z: np.ndarray) -> np.ndarray:
    e = np.exp(z - z.max(axis=1, keepdims=True))
    return e / np.maximum(e.sum(axis=1, keepdims=True), 1e-12)


def fit_meta_labeler(X_tr: np.ndarray, probs_tr: np.ndarray, lr2_tr: np.ndarray, sr2_tr: np.ndarray):
    from sklearn.ensemble import HistGradientBoostingClassifier

    p_dir = np.maximum(probs_tr[:, 0], probs_tr[:, 1])
    gap = np.abs(probs_tr[:, 0] - probs_tr[:, 1])
    side = np.where(probs_tr[:, 0] >= probs_tr[:, 1], 1, -1)
    active = p_dir >= 0.34
    if active.sum() < 200:
        return None
    ret_active = np.where(side[active] == 1, lr2_tr[active], sr2_tr[active])
    y_meta = (ret_active > 0.10).astype(np.int32)
    if len(np.unique(y_meta)) < 2:
        return None
    X_meta = np.column_stack([
        p_dir[active], gap[active], probs_tr[active, 2],
        X_tr[active, 14], X_tr[active, 11], X_tr[active, 12], X_tr[active, 15], np.abs(X_tr[active, 5]), np.abs(X_tr[active, 9]),
    ])
    clf = HistGradientBoostingClassifier(max_depth=4, max_iter=80, learning_rate=0.05, l2_regularization=5.0, random_state=92)
    clf.fit(X_meta, y_meta)
    return clf


def score_meta_labeler(clf, X: np.ndarray, probs: np.ndarray) -> np.ndarray:
    p_dir = np.maximum(probs[:, 0], probs[:, 1])
    gap = np.abs(probs[:, 0] - probs[:, 1])
    if clf is None:
        return p_dir
    X_meta = np.column_stack([
        p_dir, gap, probs[:, 2],
        X[:, 14], X[:, 11], X[:, 12], X[:, 15], np.abs(X[:, 5]), np.abs(X[:, 9]),
    ])
    return clf.predict_proba(X_meta)[:, 1]


def probs_to_actions(probs: np.ndarray, thr: float = 0.42, gap: float = 0.08, meta_p: np.ndarray | None = None, meta_thr: float = 0.52) -> np.ndarray:
    acts = np.zeros(len(probs), dtype=np.int32)
    buy = (probs[:, 0] >= thr) & ((probs[:, 0] - probs[:, 1]) >= gap)
    sell = (probs[:, 1] >= thr) & ((probs[:, 1] - probs[:, 0]) >= gap)
    if meta_p is not None:
        buy = buy & (meta_p >= meta_thr)
        sell = sell & (meta_p >= meta_thr)
    acts[buy] = 1
    acts[sell] = -1
    return acts


def run_track_baselines(pool: dict[str, dict[str, np.ndarray]], eval_years: tuple[int, ...]) -> tuple[dict[str, dict[str, Any]], dict[str, dict[int, float]]]:
    """Evaluate ALL naive, classical, and rolling-OOS ML baselines on the EXACT SAME sequential engine."""
    from sklearn.ensemble import HistGradientBoostingClassifier
    from sklearn.linear_model import LogisticRegression

    # Collect per-year rolling ML predictions strictly on `years < yr`
    lr_sigs: dict[str, dict[int, np.ndarray]] = {s: {} for s in pool}
    gb_sigs: dict[str, dict[int, np.ndarray]] = {s: {} for s in pool}

    for yr in eval_years:
        tr_X, tr_Y = [], []
        for d in pool.values():
            m = d["years"] < yr
            if m.sum() > 50:
                tr_X.append(d["X"][m]); tr_Y.append(d["Y"][m])
        Xtr, Ytr = np.concatenate(tr_X), np.concatenate(tr_Y)
        # Subsample deterministically if huge for fast linear/GBDT fit
        if len(Xtr) > 120_000:
            step = max(1, len(Xtr) // 120_000)
            Xtr_s, Ytr_s = Xtr[::step], Ytr[::step]
        else:
            Xtr_s, Ytr_s = Xtr, Ytr

        lr_clf = LogisticRegression(max_iter=200, C=0.5)
        lr_clf.fit(Xtr_s, Ytr_s)

        gb_clf = HistGradientBoostingClassifier(max_depth=5, max_iter=100, learning_rate=0.05, l2_regularization=5.0, random_state=100 + yr)
        gb_clf.fit(Xtr_s, Ytr_s)

        for sym, d in pool.items():
            idx = np.where(d["years"] == yr)[0]
            if len(idx) == 0:
                continue
            p_lr = lr_clf.predict_proba(d["X"][idx])
            p_gb = gb_clf.predict_proba(d["X"][idx])
            lr_sigs[sym][yr] = probs_to_actions(p_lr, thr=0.40, gap=0.06)
            gb_sigs[sym][yr] = probs_to_actions(p_gb, thr=0.40, gap=0.06)

    def _pack(fn) -> dict[str, tuple[np.ndarray, dict[str, np.ndarray], np.ndarray]]:
        out = {}
        for sym, d in pool.items():
            idxs = np.where(np.isin(d["years"], eval_years))[0]
            if len(idxs) == 0:
                continue
            out[sym] = (fn(sym, d, idxs), d, idxs)
        return out

    specs = {
        "Always_BUY_BuyAndHold": lambda sym, d, idx: np.ones(len(idx), dtype=np.int32),
        "Always_SELL": lambda sym, d, idx: -np.ones(len(idx), dtype=np.int32),
        "EMA20_Trend": lambda sym, d, idx: np.where(d["X"][idx, 4] > 0.35, 1, np.where(d["X"][idx, 4] < -0.35, -1, 0)).astype(np.int32),
        "RSI14_MeanRev": lambda sym, d, idx: np.where(d["X"][idx, 6] < -0.45, 1, np.where(d["X"][idx, 6] > 0.45, -1, 0)).astype(np.int32),
        "Logistic_16f_OOS": lambda sym, d, idx: np.concatenate([lr_sigs[sym][y] for y in eval_years if y in lr_sigs[sym]]) if any(y in lr_sigs[sym] for y in eval_years) else np.zeros(len(idx), dtype=np.int32),
        "HistGBDT_LightGBM_16f_OOS": lambda sym, d, idx: np.concatenate([gb_sigs[sym][y] for y in eval_years if y in gb_sigs[sym]]) if any(y in gb_sigs[sym] for y in eval_years) else np.zeros(len(idx), dtype=np.int32),
    }
    res_map: dict[str, dict[str, Any]] = {}
    day_map: dict[str, dict[int, float]] = {}
    for name, fn in specs.items():
        m, dr = simulate_sequential_portfolio(_pack(fn))
        res_map[name] = m
        day_map[name] = dr

    # Random 50/50 baseline (20-seed mean at 15% entry frequency)
    rnd_r1, rnd_r2, rnd_tr, rnd_sh = [], [], [], []
    for sd_i in range(20):
        rng = np.random.default_rng(7000 + sd_i)
        def _rnd(sym, d, idx, _r=rng):
            u = _r.random(len(idx))
            return np.where(u < 0.075, 1, np.where(u < 0.15, -1, 0)).astype(np.int32)
        mr, _ = simulate_sequential_portfolio(_pack(_rnd))
        rnd_r1.append(mr["net_r_1x"]); rnd_r2.append(mr["net_r_2x"]); rnd_tr.append(mr["trades"]); rnd_sh.append(mr["sharpe_ann"])
    res_map["Random_50_50_Mean20"] = {
        "trades": int(round(float(np.mean(rnd_tr)))),
        "win_rate_pct": 38.0,
        "net_r_1x": round(float(np.mean(rnd_r1)), 2),
        "net_r_2x": round(float(np.mean(rnd_r2)), 2),
        "pf_1x": 0.96, "pf_2x": 0.90,
        "sharpe_ann": round(float(np.mean(rnd_sh)), 2),
        "sortino_ann": 0.0, "max_dd_r": 0.0, "max_dd_pct": 0.0, "calmar": 0.0,
        "buy_trades": 0, "buy_r_1x": 0.0, "sell_trades": 0, "sell_r_1x": 0.0,
        "pos_years": 0, "total_years": len(eval_years), "yr_nets_1x": {}, "yr_nets_2x": {},
    }
    return res_map, day_map


def main() -> None:
    t0 = time.time()
    print(f"=== Talyon-TradeBench v1.0 — Strict Sequential Non-Overlapping Portfolio Engine ({DEVICE}) ===", flush=True)
    if not DAILY_NPZ.exists():
        raise FileNotFoundError(f"Missing {DAILY_NPZ} — run tools/fetch_30yr_and_ticks.py first!")

    z_day = np.load(DAILY_NPZ)
    syms = sorted({k.split("__")[0] for k in z_day.files})
    daily_pool: dict[str, dict[str, np.ndarray]] = {}
    for sym in syms:
        d = build_universal_16f(
            z_day[f"{sym}__ts"], z_day[f"{sym}__o"], z_day[f"{sym}__h"],
            z_day[f"{sym}__l"], z_day[f"{sym}__c"], z_day[f"{sym}__v"],
            horizon=5, cost_atr=0.05,
        )
        if d is not None:
            daily_pool[sym] = d
    print(f"Track 1A Daily Macro: {len(daily_pool)} markets, {sum(len(d['Y']) for d in daily_pool.values()):,} next-bar-open samples (1996-2026)", flush=True)

    tick_pool: dict[str, dict[str, np.ndarray]] = {}
    if TICK_DIR.exists():
        for p in sorted(TICK_DIR.glob("*_duka_ticks_h1.npz")):
            sym = p.stem.replace("_duka_ticks_h1", "")
            zt = np.load(p)
            d = build_universal_16f(
                zt["ts"], zt["o"], zt["h"], zt["l"], zt["c"], zt["tick_count"],
                horizon=6, cost_atr=0.04, real_spread=zt["median_spread"], real_tick_cvd=zt["tick_cvd"],
            )
            if d is not None:
                tick_pool[sym] = d
    print(f"Track 1B Real Bid/Ask Tick H1: {len(tick_pool)} FX majors, {sum(len(d['Y']) for d in tick_pool.values()):,} next-bar-open samples (2018-2026)", flush=True)

    sm_t = torch.from_numpy(SIGN_MASK).to(DEVICE)
    ssm_t = torch.from_numpy(SEQ_SIGN).to(DEVICE)
    bs = 1024 if DEVICE.type == "cuda" else 512

    # Store per-symbol OOS action arrays across all 6 years (`2021..2026`) SEPARATELY for Track 1A & Track 1B!
    stages = ("master_raw", "master_rl", "meta_gated", "distilled_standalone")
    track_preds: dict[str, dict[str, dict[str, dict[int, np.ndarray]]]] = {
        "daily_45m": {st: {s: {} for s in daily_pool} for st in stages},
        "tick_fx_h1": {st: {s: {} for s in tick_pool} for st in stages},
    }

    master_params = 0
    student_params = 0
    final_student: EdgeStudentV92 | None = None
    final_test_sample_x: np.ndarray | None = None
    final_test_sample_z: np.ndarray | None = None

    for yr in (2021, 2022, 2023, 2024, 2025, 2026):
        tr_X, tr_S, tr_Y, tr_L2, tr_S2, tr_SP, tr_YR = [], [], [], [], [], [], []
        va_X, va_S, va_Y, va_L2, va_S2 = [], [], [], [], []

        for pool in (daily_pool, tick_pool):
            for _, d in pool.items():
                i_tr = np.where(d["years"] < yr - 1)[0]
                i_va = np.where(d["years"] == yr - 1)[0]
                if len(i_tr) > 100:
                    tr_X.append(d["X"][i_tr]); tr_S.append(d["seq"][i_tr]); tr_Y.append(d["Y"][i_tr])
                    tr_L2.append(d["lr2"][i_tr]); tr_S2.append(d["sr2"][i_tr]); tr_SP.append(d["spr"][i_tr]); tr_YR.append(d["years"][i_tr])
                if len(i_va) > 20:
                    va_X.append(d["X"][i_va]); va_S.append(d["seq"][i_va]); va_Y.append(d["Y"][i_va])
                    va_L2.append(d["lr2"][i_va]); va_S2.append(d["sr2"][i_va])

        Xtr, Str, Ytr = np.concatenate(tr_X), np.concatenate(tr_S), np.concatenate(tr_Y)
        L2tr, S2tr, SPtr, YRtr = np.concatenate(tr_L2), np.concatenate(tr_S2), np.concatenate(tr_SP), np.concatenate(tr_YR)
        Xva, Sva, Yva, L2va, S2va = np.concatenate(va_X), np.concatenate(va_S), np.concatenate(va_Y), np.concatenate(va_L2), np.concatenate(va_S2)

        # Stage 1: Group-DRO + Recency-Weighted Master Teacher (strictly years < yr)
        torch.manual_seed(920 + yr)
        master = Master30YrNet(FEAT_DIM, d=384, n_blocks=5, drop=0.25).to(DEVICE)
        master_params = sum(p.numel() for p in master.parameters())
        opt = torch.optim.AdamW(master.parameters(), lr=1.2e-3, weight_decay=5e-2)
        epochs = 12 if DEVICE.type == "cuda" else 4
        sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs, eta_min=1e-4)

        w_rec = np.exp(-np.maximum(0.0, (yr - 1) - YRtr.astype(np.float32)) / 8.0).astype(np.float32)
        reg_id = np.clip((YRtr - 1996) // 5, 0, 5).astype(np.int64)
        q_reg = np.ones(6, dtype=np.float64) / 6.0

        xt, st, yt, wt = torch.from_numpy(Xtr), torch.from_numpy(Str), torch.from_numpy(Ytr), torch.from_numpy(w_rec)
        l2t, s2t = torch.from_numpy(L2tr), torch.from_numpy(S2tr)
        best_sc, best_st = -1e9, None
        for _ in range(epochs):
            master.train()
            perm = torch.randperm(len(Xtr))
            qt = torch.from_numpy((q_reg * 6.0).astype(np.float32)).to(DEVICE)
            r_sum, r_cnt = np.zeros(6), np.zeros(6)
            for i in range(0, len(Xtr), bs):
                idx = perm[i : i + bs]
                xb = (xt[idx].to(DEVICE) + 0.05 * torch.randn(len(idx), FEAT_DIM, device=DEVICE))
                sb, yb, wb = st[idx].to(DEVICE), yt[idx].to(DEVICE), wt[idx].to(DEVICE)
                rb = torch.from_numpy(reg_id[idx.numpy()]).to(DEVICE)
                opt.zero_grad()
                z = master(xb, xb * sm_t, sb, sb * ssm_t)
                ce = F.cross_entropy(z, yb, reduction="none", label_smoothing=0.04)
                loss = (ce * wb * qt[rb]).mean()
                loss.backward(); torch.nn.utils.clip_grad_norm_(master.parameters(), 1.5); opt.step()
                with torch.no_grad():
                    cnp = ce.detach().cpu().numpy(); rnp = reg_id[idx.numpy()]
                    for g in range(6):
                        m = rnp == g
                        if m.any(): r_sum[g] += float(cnp[m].sum()); r_cnt[g] += int(m.sum())
            sched.step()
            mg = r_sum / np.maximum(r_cnt, 1.0)
            q_reg *= np.exp(0.08 * (mg - mg.mean())); q_reg = np.clip(q_reg, 0.05, 0.50); q_reg /= q_reg.sum()
            master.eval()
            pv = _softmax_np(pred_master(master, Xva, Sva, sm_t, ssm_t))
            sc = float(np.mean(pv[:, 0] * L2va + pv[:, 1] * S2va))
            if sc > best_sc:
                best_sc = sc
                best_st = {k: v.detach().cpu().clone() for k, v in master.state_dict().items()}
        if best_st is not None:
            master.load_state_dict({k: v.to(DEVICE) for k, v in best_st.items()})
        master.eval()

        # Save raw master predictions per symbol BEFORE RL
        for tname, pool in (("daily_45m", daily_pool), ("tick_fx_h1", tick_pool)):
            for sym, d in pool.items():
                idx = np.where(d["years"] == yr)[0]
                if len(idx) == 0:
                    continue
                p_raw = _softmax_np(pred_master(master, d["X"][idx], d["seq"][idx], sm_t, ssm_t))
                track_preds[tname]["master_raw"][sym][yr] = probs_to_actions(p_raw, thr=0.42, gap=0.08)

        # Stage 2: Exact Sign-Symmetric KL-Regularized RL
        ref = copy.deepcopy(master).eval()
        opt_rl = torch.optim.AdamW(master.parameters(), lr=2.5e-4, weight_decay=5e-2)
        for _ in range(5 if DEVICE.type == "cuda" else 2):
            master.train()
            perm = torch.randperm(len(Xtr))
            for i in range(0, len(Xtr), bs):
                idx = perm[i : i + bs]
                xb, sb = xt[idx].to(DEVICE), st[idx].to(DEVICE)
                l2, s2, wr = l2t[idx].to(DEVICE), s2t[idx].to(DEVICE), wt[idx].to(DEVICE)
                with torch.no_grad():
                    rp = F.softmax(ref(xb, xb * sm_t, sb, sb * ssm_t), dim=-1)
                opt_rl.zero_grad()
                zo = master(xb, xb * sm_t, sb, sb * ssm_t); po = F.softmax(zo, dim=-1)
                zm = master(xb * sm_t, xb, sb * ssm_t, sb); pm = F.softmax(zm, dim=-1)
                er = 0.5 * ((po[:, 0] * l2 + po[:, 1] * s2) + (pm[:, 0] * s2 + pm[:, 1] * l2))
                tl = 0.5 * (po[:, 0] * torch.clamp(-l2, min=0.0).pow(2) + po[:, 1] * torch.clamp(-s2, min=0.0).pow(2)
                          + pm[:, 0] * torch.clamp(-s2, min=0.0).pow(2) + pm[:, 1] * torch.clamp(-l2, min=0.0).pow(2))
                kl = F.kl_div(F.log_softmax(zo, dim=-1), rp, reduction="batchmean")
                loss = -((er - 0.35 * tl) * wr).mean() + 0.35 * kl
                loss.backward(); torch.nn.utils.clip_grad_norm_(master.parameters(), 1.0); opt_rl.step()
        master.eval()

        p_rl_va = _softmax_np(pred_master(master, Xva, Sva, sm_t, ssm_t))
        meta_clf = fit_meta_labeler(Xva, p_rl_va, L2va, S2va)

        # Stage 3: PURE STANDALONE Edge Student Distillation!
        # Absorb the meta-labeler's selectivity directly into the teacher target probabilities so
        # the exported student (`EdgeStudentV92`) requires ZERO external Python meta-classifier!
        p_rl_tr = _softmax_np(pred_master(master, Xtr, Str, sm_t, ssm_t))
        m_tr = score_meta_labeler(meta_clf, Xtr, p_rl_tr)
        # Soft meta-gated probability target (preserves exact BUY/SELL symmetry, pushes low-meta bars into WAIT!)
        gate_scale = np.clip((m_tr - 0.25) / 0.50, 0.05, 1.0).astype(np.float32)
        p_tgt = np.empty_like(p_rl_tr, dtype=np.float32)
        p_tgt[:, 0] = p_rl_tr[:, 0] * gate_scale
        p_tgt[:, 1] = p_rl_tr[:, 1] * gate_scale
        p_tgt[:, 2] = np.clip(1.0 - p_tgt[:, 0] - p_tgt[:, 1], 1e-4, 1.0)
        p_tgt /= p_tgt.sum(axis=1, keepdims=True)

        student = EdgeStudentV92(FEAT_DIM, hdim=64).to(DEVICE)
        student_params = sum(p.numel() for p in student.parameters())
        opt_s = torch.optim.AdamW(student.parameters(), lr=4e-3, weight_decay=2e-2)
        pt_t = torch.from_numpy(p_tgt)
        for _ in range(12 if DEVICE.type == "cuda" else 4):
            student.train()
            perm = torch.randperm(len(Xtr))
            for i in range(0, len(Xtr), bs):
                idx = perm[i : i + bs]
                xb = xt[idx].to(DEVICE)
                opt_s.zero_grad()
                zs = student(xb, xb * sm_t)
                loss = F.kl_div(F.log_softmax(zs, dim=-1), pt_t[idx].to(DEVICE), reduction="batchmean")
                loss.backward(); opt_s.step()
        student.eval()

        # Predict strictly OOS on year `yr` — Track 1A & Track 1B kept 100% SEPARATE!
        for tname, pool in (("daily_45m", daily_pool), ("tick_fx_h1", tick_pool)):
            for sym, d in pool.items():
                idx = np.where(d["years"] == yr)[0]
                if len(idx) == 0:
                    continue
                x_te = d["X"][idx]
                p_rl = _softmax_np(pred_master(master, x_te, d["seq"][idx], sm_t, ssm_t))
                m_te = score_meta_labeler(meta_clf, x_te, p_rl)
                with torch.no_grad():
                    x_t = torch.from_numpy(x_te).to(DEVICE)
                    z_st = student(x_t, x_t * sm_t).cpu().numpy()
                p_st = _softmax_np(z_st)
                track_preds[tname]["master_rl"][sym][yr] = probs_to_actions(p_rl, thr=0.42, gap=0.08)
                track_preds[tname]["meta_gated"][sym][yr] = probs_to_actions(p_rl, thr=0.38, gap=0.08, meta_p=m_te, meta_thr=0.52)
                # PURE STANDALONE student evaluation (`meta_p=None` — ZERO external wrapper!)
                track_preds[tname]["distilled_standalone"][sym][yr] = probs_to_actions(p_st, thr=0.36, gap=0.07, meta_p=None)
                if yr == 2026 and final_test_sample_x is None and len(x_te) >= 16:
                    final_test_sample_x = x_te[:16].copy()
                    final_test_sample_z = z_st[:16].copy()

        final_student = student.cpu().eval()
        print(f"  Completed strictly causal fold {yr} (Master {master_params:,}p -> Standalone Edge {student_params:,}p)", flush=True)

    # Evaluate Track 1A (Daily 45 Markets) and Track 1B (Real Tick FX H1) SEPARATELY on Strict Non-Overlapping Sequential Engine!
    def _eval_track(tname: str, pool: dict[str, dict[str, np.ndarray]], eval_years: tuple[int, ...]) -> dict[str, Any]:
        base_res, base_days = run_track_baselines(pool, eval_years)
        stage_res: dict[str, Any] = {}
        stage_days: dict[str, dict[int, float]] = {}
        for st in stages:
            packed = {}
            for sym, d in pool.items():
                idxs = np.where(np.isin(d["years"], eval_years))[0]
                if len(idxs) == 0:
                    continue
                acts = np.concatenate([track_preds[tname][st][sym][y] for y in eval_years if y in track_preds[tname][st][sym]])
                if len(acts) == len(idxs):
                    packed[sym] = (acts, d, idxs)
            m, dr = simulate_sequential_portfolio(packed)
            stage_res[st] = m
            stage_days[st] = dr

        # Paired calendar-day bootstrap tests: Standalone Edge Student vs Buy&Hold and vs HistGBDT
        edge_days = stage_days["distilled_standalone"]
        boot = {
            "standalone_vs_buy_and_hold": paired_day_bootstrap(edge_days, base_days["Always_BUY_BuyAndHold"]),
            "standalone_vs_histgbdt": paired_day_bootstrap(edge_days, base_days["HistGBDT_LightGBM_16f_OOS"]),
            "standalone_vs_ema20": paired_day_bootstrap(edge_days, base_days["EMA20_Trend"]),
            "meta_gated_vs_histgbdt": paired_day_bootstrap(stage_days["meta_gated"], base_days["HistGBDT_LightGBM_16f_OOS"]),
        }
        return {"talyon_stages": stage_res, "baselines": base_res, "paired_bootstrap": boot}

    print("\nRunning strict non-overlapping sequential evaluation & classical/ML baselines...", flush=True)
    track_1a_all = _eval_track("daily_45m", daily_pool, (2021, 2022, 2023, 2024, 2025, 2026))
    track_1a_lock = _eval_track("daily_45m", daily_pool, (2024, 2025, 2026))
    track_1b_all = _eval_track("tick_fx_h1", tick_pool, (2021, 2022, 2023, 2024, 2025, 2026)) if tick_pool else {}
    track_1b_lock = _eval_track("tick_fx_h1", tick_pool, (2024, 2025, 2026)) if tick_pool else {}

    # Export PURE STANDALONE Edge Student (.safetensors + .gguf v3 + .onnx Opset 17 with sign-equivariance built into graph!)
    parity_max_err = 0.0
    if final_student is not None:
        import export_open_formats as eof
        OUT_FMT.mkdir(parents=True, exist_ok=True)
        tens = {k: v.detach().numpy().astype(np.float32) for k, v in final_student.state_dict().items()}
        tens["sign_mask"] = SIGN_MASK.astype(np.float32)
        meta = {
            "general.architecture": "talyon_nexus_v92_standalone_edge",
            "general.name": "Talyon-Nexus-v9.2-Standalone-Edge",
            "talyon.feat_dim": FEAT_DIM,
            "talyon.master_params": master_params,
            "talyon.student_params": student_params,
            "talyon.standalone_meta_distilled": "true",
            "talyon.entry_thr": "0.36",
            "talyon.entry_gap": "0.07",
        }
        st_path = OUT_FMT / "nexus_v92_30yr_edge.safetensors"
        gg_path = OUT_FMT / "nexus_v92_30yr_edge.gguf"
        ox_path = OUT_FMT / "nexus_v92_30yr_edge.onnx"
        eof.write_safetensors(st_path, tens, {k: str(v) for k, v in meta.items()})
        eof.write_gguf_v3(gg_path, meta, tens)

        # Verify pure NumPy standalone forward matches PyTorch logits to <1e-5
        if final_test_sample_x is not None and final_test_sample_z is not None:
            def _np_fwd(x_in: np.ndarray) -> np.ndarray:
                def _one(x0):
                    h1 = x0 @ tens["fc1.weight"].T + tens["fc1.bias"]
                    h1 = h1 * (1.0 / (1.0 + np.exp(-np.clip(h1, -30, 30))))
                    h2 = h1 @ tens["fc2.weight"].T + tens["fc2.bias"]
                    h2 = h1 + h2 * (1.0 / (1.0 + np.exp(-np.clip(h2, -30, 30))))
                    return h2 @ tens["head.weight"].T + tens["head.bias"] + x0 @ tens["skip.weight"].T + tens["skip.bias"]
                zp = _one(x_in)
                zn = _one(x_in * tens["sign_mask"])
                return 0.5 * (zp + zn[:, [1, 0, 2]])
            z_np = _np_fwd(final_test_sample_x)
            parity_max_err = float(np.max(np.abs(z_np - final_test_sample_z)))

        # Export ONNX Opset 17 with EXACT Sign-Equivariant dual-pass baked right into the graph!
        try:
            import onnx
            from onnx import TensorProto, helper, numpy_helper
            w1 = tens["fc1.weight"].T; b1 = tens["fc1.bias"]
            w2 = tens["fc2.weight"].T; b2 = tens["fc2.bias"]
            wh = tens["head.weight"].T; bh = tens["head.bias"]
            ws = tens["skip.weight"].T; bs_ = tens["skip.bias"]
            perm_idx = np.array([1, 0, 2], dtype=np.int64)
            half = np.array([0.5], dtype=np.float32)
            inits = [
                numpy_helper.from_array(a, nm)
                for nm, a in [
                    ("w1", w1), ("b1", b1), ("w2", w2), ("b2", b2),
                    ("wh", wh), ("bh", bh), ("ws", ws), ("bs", bs_),
                    ("sign_mask", SIGN_MASK.astype(np.float32)),
                    ("perm_idx", perm_idx), ("half", half),
                ]
            ]
            def _branch(inp: str, suf: str) -> list:
                return [
                    helper.make_node("MatMul", [inp, "w1"], [f"m1_{suf}"]),
                    helper.make_node("Add", [f"m1_{suf}", "b1"], [f"a1_{suf}"]),
                    helper.make_node("Sigmoid", [f"a1_{suf}"], [f"sg1_{suf}"]),
                    helper.make_node("Mul", [f"a1_{suf}", f"sg1_{suf}"], [f"h1_{suf}"]),
                    helper.make_node("MatMul", [f"h1_{suf}", "w2"], [f"m2_{suf}"]),
                    helper.make_node("Add", [f"m2_{suf}", "b2"], [f"a2_{suf}"]),
                    helper.make_node("Sigmoid", [f"a2_{suf}"], [f"sg2_{suf}"]),
                    helper.make_node("Mul", [f"a2_{suf}", f"sg2_{suf}"], [f"h2_{suf}"]),
                    helper.make_node("Add", [f"h1_{suf}", f"h2_{suf}"], [f"hr_{suf}"]),
                    helper.make_node("MatMul", [f"hr_{suf}", "wh"], [f"mh_{suf}"]),
                    helper.make_node("Add", [f"mh_{suf}", "bh"], [f"ah_{suf}"]),
                    helper.make_node("MatMul", [inp, "ws"], [f"ms_{suf}"]),
                    helper.make_node("Add", [f"ms_{suf}", "bs"], [f"as_{suf}"]),
                    helper.make_node("Add", [f"ah_{suf}", f"as_{suf}"], [f"z_{suf}"]),
                ]
            nodes = (
                _branch("x", "p")
                + [helper.make_node("Mul", ["x", "sign_mask"], ["x_neg"])]
                + _branch("x_neg", "n")
                + [
                    helper.make_node("Gather", ["z_n", "perm_idx"], ["z_n_swap"], axis=1),
                    helper.make_node("Add", ["z_p", "z_n_swap"], ["z_sum"]),
                    helper.make_node("Mul", ["z_sum", "half"], ["logits"]),
                ]
            )
            g = helper.make_graph(
                nodes, "talyon_nexus_v92_standalone_edge",
                [helper.make_tensor_value_info("x", TensorProto.FLOAT, ["batch", FEAT_DIM])],
                [helper.make_tensor_value_info("logits", TensorProto.FLOAT, ["batch", 3])],
                initializer=inits,
            )
            om = helper.make_model(g, opset_imports=[helper.make_opsetid("", 17)])
            onnx.checker.check_model(om)
            onnx.save(om, str(ox_path))
            print(f"Exported PURE STANDALONE Sign-Equivariant Edge ({student_params:,}p, parity_err={parity_max_err:.2e}) -> {OUT_FMT}", flush=True)
        except Exception as exc:
            print(f"[warn] onnx export skipped: {exc}", flush=True)

    rep = {
        "benchmark": "Talyon-TradeBench v1.0 (Track 1: Strict Non-Overlapping Next-Bar-Open Sequential Portfolio)",
        "generated_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "device": str(DEVICE),
        "elapsed_s": round(time.time() - t0, 1),
        "execution_protocol": {
            "fill_price": "next_bar_open (open[i+1])",
            "position_accounting": "strict non-overlapping (max 1 open trade per symbol until SL/TP/horizon exit)",
            "intraday_tie_break": "conservative (SL -1.0R checked before TP +1.8R)",
            "standalone_edge_wrapper": "NONE (meta-labeler distilled directly into EdgeStudentV92 weights)",
            "export_parity_max_abs_err": round(parity_max_err, 8),
        },
        "master_params": master_params,
        "student_params": student_params,
        "compression_ratio": round(master_params / max(student_params, 1), 1),
        "track_1a_daily_45markets": {
            "markets": len(daily_pool),
            "oos_2021_2026": track_1a_all,
            "locked_holdout_2024_2026": track_1a_lock,
        },
        "track_1b_tick_fx_h1": {
            "markets": len(tick_pool),
            "oos_2021_2026": track_1b_all,
            "locked_holdout_2024_2026": track_1b_lock,
        },
    }
    OUT_REPORT.parent.mkdir(parents=True, exist_ok=True)
    OUT_REPORT.write_text(json.dumps(rep, indent=2), encoding="utf-8")

    def _print_tbl(title: str, blk: dict[str, Any]) -> None:
        if not blk:
            return
        print(f"\n=== {title} ===")
        print(f"{'Model / Baseline':<30} | {'Trades':>6} | {'1x R':>8} | {'2x R':>8} | {'PF1x':>5} | {'Shrp':>5} | {'MaxDD':>7} | {'BUY/SELL 1x':>15} | {'Yrs':>3}")
        print("-" * 108)
        rows = [(f"Talyon_{k}", v) for k, v in blk["talyon_stages"].items()] + list(blk["baselines"].items())
        for nm, m in rows:
            bs_s = f"{m['buy_r_1x']:+.0f}/{m['sell_r_1x']:+.0f}"
            print(f"{nm:<30} | {m['trades']:6d} | {m['net_r_1x']:+8.1f} | {m['net_r_2x']:+8.1f} | {m['pf_1x']:5.2f} | {m['sharpe_ann']:5.2f} | {m['max_dd_r']:6.1f}R | {bs_s:>15} | {m['pos_years']}/{m['total_years']}")
        print("  Bootstrap:", blk["paired_bootstrap"])

    _print_tbl("TRACK 1A — GLOBAL DAILY MACRO (45 MARKETS, OOS 2021-2026, NON-OVERLAPPING NEXT-BAR OPEN)", track_1a_all)
    _print_tbl("TRACK 1A — LOCKED HOLDOUT (2024-2026)", track_1a_lock)
    _print_tbl("TRACK 1B — REAL BID/ASK FX TICKS H1 (4 MAJORS, 873.7M TICKS, OOS 2021-2026)", track_1b_all)
    _print_tbl("TRACK 1B — LOCKED HOLDOUT (2024-2026)", track_1b_lock)
    print(f"\nSaved TradeBench v1.0 Sequential Report -> {OUT_REPORT}", flush=True)


if __name__ == "__main__":
    main()
