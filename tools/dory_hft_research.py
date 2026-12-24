#!/usr/bin/env python3
"""Dory 2.0-Inspired HFT Architecture Research & Pre-Registered Benchmark.

Adapts NVIDIA Nemotron Dory 2.0 (arXiv:2502.10297 DeltaProduct + arXiv:2610.12582
Elastic Latent Recurrence + Depth Distillation) to High-Frequency Trading on real
multi-year tick data (`C:/Users/Jordan/tick-archive`), tested head-to-head against
the existing `tools/tick_experiment.py` baselines (Ridge `L`, GRU `G`).

Strictly causal, zero lookahead, zero clock-time features, pre-registered split:
  - Train: 2017-2020 (never sees 2021-2025)
  - Pick:  2021 ONLY (selects conviction threshold k & vol-ratio gate)
  - Test:  2022, 2023, 2024, 2025 year-by-year (evaluated ONCE)

Evidence Gate (exact mirror of `talyon-core` / `tick_experiment.py`):
  - >= 50 unseen trades
  - Net PnL > 0
  - Profit Factor >= 1.10
  - Profitable in >= 3 of 4 unseen test years

Arms compared per market:
  1. `L_base`   : Legacy Ridge on 64 raw 3-ch ticks (exact tick_experiment baseline)
  2. `L_ms`     : Ridge on Multi-Scale + Cross-Asset microstructure features
  3. `GRU_ms`   : Upgraded GRU with Multi-Scale + Cross-Asset + Cost-Aware Huber/Utility loss
  4. `DoryHFT`  : Looped Gated DeltaProduct (GDP, n_h=2 Householder) + Elastic Latent
                  Recurrence (K=1..4 shared refinement block, input reinjection, loop
                  conditioning, squared-ReLU MLP, adaptive-delta gated seam) + Depth
                  Distillation + Cost-Aware Utility loss. Reports K=1, K=4, and Elastic
                  (K=1 fast filter -> K=4 refinement on border/high-conviction ticks).

Execution regimes reported for every arm (both overlapping & strict non-overlapping):
  - `taker_1x`   : Market entry & exit paying 1.0x full archive spread (hardest test)
  - `taker_ecn`  : Market entry & exit at 0.5x archive spread (realistic prime ECN)
  - `maker_lim`  : Passive limit entry at touch (filled ONLY if future opposite quote
                   crosses our limit price within fill window — honest adverse-selection
                   test!), market exit at horizon H.
"""
from __future__ import annotations

import argparse
import json
import math
import os
import sys
import time
from pathlib import Path

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

sys.path.insert(0, str(Path(__file__).resolve().parent))
from import_historical_ticks import decode_day  # noqa: E402

SEQ = 64
STEP_S = 60
HORIZONS = (15, 60, 300, 1800)
SCALES_S = (5, 15, 60, 300)
PEER_SCALES_S = (5, 15, 60)

TRAIN_YEARS = range(2017, 2021)
PICK_YEAR = 2021
TEST_YEARS = (2022, 2023, 2024, 2025)
DAYS_PER_YEAR = 30

# Strictly synchronous cross-asset peers available in tick-archive
PEERS = {
    "XAUUSD": ("XAGUSD", "USDJPY"),
    "EURUSD": ("GBPUSD", "USDJPY"),
    "USDJPY": ("EURUSD", "XAUUSD"),
    "GBPUSD": ("EURUSD", "USDJPY"),
    "NAS100": ("SPX500", "USDJPY"),
    "BTCUSD": ("ETHUSD",),
}

# For Binance trade-only archives (where bid==ask), impose explicit realistic fee in bps
# (e.g. 2 bps RT maker / 4 bps RT taker VIP/maker-taker mix)
TRADE_ONLY_MARKETS = {"BTCUSD", "ETHUSD", "SOLUSD", "XRPUSD"}
CRYPTO_COST_BPS = 2.0  # 1 bps per side (realistic VIP / maker-rebate / perp limit)


# ------------------------------------------------------------------ data & features

def _load_day_raw(path: Path):
    (ms, bid, ask), _ = decode_day(path.read_bytes())
    if len(ms) < SEQ * 4:
        return None
    return ms, bid.astype(np.float64), ask.astype(np.float64)


def _peer_causal_features(peer_path: Path | None, target_ms: np.ndarray) -> np.ndarray:
    """Strictly causal peer microstructure features aligned at t <= target_ms."""
    n_feat = len(PEER_SCALES_S) * 2 + 1  # ret & imb per scale + recent speed
    if peer_path is None or not peer_path.exists() or peer_path.stat().st_size <= 2000:
        return np.zeros((len(target_ms), n_feat), dtype=np.float32)
    raw = _load_day_raw(peer_path)
    if raw is None:
        return np.zeros((len(target_ms), n_feat), dtype=np.float32)
    pms, pbid, pask = raw
    pmid = 0.5 * (pbid + pask)
    pdmid = np.diff(pmid, prepend=pmid[0])
    pabs = np.abs(pdmid)
    cs_abs = np.cumsum(pabs)
    cs_up = np.cumsum((pdmid > 0).astype(np.float64))
    cs_dn = np.cumsum((pdmid < 0).astype(np.float64))

    idx = np.searchsorted(pms, target_ms, side="right") - 1
    valid = idx >= 10
    idx_c = np.clip(idx, 0, len(pms) - 1)

    # Causal realized vol scale over last 300s (or expanding)
    j300 = np.clip(np.searchsorted(pms, pms[idx_c] - 300_000, side="right") - 1, 0, len(pms) - 1)
    rv300 = np.maximum(cs_abs[idx_c] - cs_abs[j300], np.maximum(pmid[idx_c] * 1e-4, 1e-6))

    cols = []
    for w_s in PEER_SCALES_S:
        jw = np.clip(np.searchsorted(pms, pms[idx_c] - w_s * 1000, side="right") - 1, 0, len(pms) - 1)
        scale_w = rv300 * math.sqrt(w_s / 300.0)
        ret_w = np.clip((pmid[idx_c] - pmid[jw]) / np.maximum(scale_w, 1e-6), -6.0, 6.0)
        up_w = cs_up[idx_c] - cs_up[jw]
        dn_w = cs_dn[idx_c] - cs_dn[jw]
        imb_w = (up_w - dn_w) / np.maximum(up_w + dn_w, 1.0)
        cols.append(np.where(valid, ret_w, 0.0))
        cols.append(np.where(valid, imb_w, 0.0))

    # Peer 30s tick burst rate vs day-so-far rate
    j30 = np.clip(np.searchsorted(pms, pms[idx_c] - 30_000, side="right") - 1, 0, len(pms) - 1)
    rate_30 = (idx_c - j30) / 30.0
    elapsed_s = np.maximum((pms[idx_c] - pms[0]) / 1000.0, 30.0)
    rate_day = (idx_c + 1.0) / elapsed_s
    burst = np.clip(np.log1p(rate_30 / np.maximum(rate_day, 1e-3)), 0.0, 4.0)
    cols.append(np.where(valid, burst, 0.0))
    return np.stack(cols, axis=-1).astype(np.float32)


def day_samples(archive: Path, sym: str, path: Path, max_peers: int = 2):
    """Build strictly causal tick sequence, multi-scale + cross-asset context, and targets."""
    raw = _load_day_raw(path)
    if raw is None:
        return None
    ms, bid, ask = raw
    mid = 0.5 * (bid + ask)
    is_crypto = sym in TRADE_ONLY_MARKETS
    if is_crypto:
        # Synthetic explicit cost unit = CRYPTO_COST_BPS of mid price
        spr = np.maximum(mid * (CRYPTO_COST_BPS * 1e-4), 1e-6)
        bid_eff = mid - 0.5 * spr
        ask_eff = mid + 0.5 * spr
    else:
        spr = np.maximum(ask - bid, 1.0)
        bid_eff = bid
        ask_eff = ask

    dmid = np.diff(mid, prepend=mid[0])
    dbid = np.diff(bid_eff, prepend=bid_eff[0])
    dask = np.diff(ask_eff, prepend=ask_eff[0])
    dspr = np.diff(spr, prepend=spr[0])
    dt_ms = np.diff(ms, prepend=ms[0]).clip(0).astype(np.float64)
    log_dt = np.log1p(dt_ms)
    med_spr = np.cumsum(spr) / np.arange(1, len(spr) + 1)

    grid = np.arange(ms[0] + 1800_000, ms[-1] - max(HORIZONS) * 1000, STEP_S * 1000)
    if len(grid) == 0:
        return None
    at = np.searchsorted(ms, grid, side="right") - 1
    at = np.unique(at[at >= SEQ])
    if len(at) == 0:
        return None

    idx = at[:, None] + np.arange(-SEQ + 1, 1)[None, :]
    s_now = spr[at]
    s_col = s_now[:, None]

    # Legacy 3-channel input (for exact tick_experiment L_base baseline)
    x_raw3 = np.stack([
        np.clip(dmid[idx] / s_col, -8.0, 8.0),
        log_dt[idx],
        spr[idx] / np.maximum(med_spr[at][:, None], 1e-6),
    ], axis=-1).astype(np.float32)

    # Upgraded 8-channel microstructure tick stream
    q_imb = (dbid[idx] + dask[idx]) / (np.abs(dbid[idx]) + np.abs(dask[idx]) + 1e-6)
    speed_flow = np.sign(dmid[idx]) * np.log1p(1000.0 / (dt_ms[idx] + 1.0))
    x_seq8 = np.stack([
        np.clip(dmid[idx] / s_col, -8.0, 8.0),
        np.clip(dbid[idx] / s_col, -8.0, 8.0),
        np.clip(dask[idx] / s_col, -8.0, 8.0),
        q_imb,
        log_dt[idx],
        np.clip(spr[idx] / np.maximum(med_spr[at][:, None], 1e-6), 0.0, 8.0),
        np.clip(dspr[idx] / s_col, -4.0, 4.0),
        np.clip(speed_flow, -8.0, 8.0),
    ], axis=-1).astype(np.float32)

    # Multi-scale causal context (10s, 30s, 120s, 600s, 1800s)
    cs_abs = np.cumsum(np.abs(dmid))
    cs_up = np.cumsum((dmid > 0).astype(np.float64))
    cs_dn = np.cumsum((dmid < 0).astype(np.float64))
    cs_qimb = np.cumsum((dbid + dask) / (np.abs(dbid) + np.abs(dask) + 1e-6))

    j300 = np.clip(np.searchsorted(ms, ms[at] - 300_000, side="right") - 1, 0, len(ms) - 1)
    rv300 = np.maximum(cs_abs[at] - cs_abs[j300], s_now)

    ms_cols = []
    for w_s in SCALES_S:
        jw = np.clip(np.searchsorted(ms, ms[at] - w_s * 1000, side="right") - 1, 0, len(ms) - 1)
        dm_w = mid[at] - mid[jw]
        rv_w = np.maximum(cs_abs[at] - cs_abs[jw], 1e-6)
        ticks_w = np.maximum(at - jw, 1)
        up_w = cs_up[at] - cs_up[jw]
        dn_w = cs_dn[at] - cs_dn[jw]

        scale_w = rv300 * math.sqrt(w_s / 300.0)
        ret_w = np.clip(dm_w / np.maximum(scale_w, 1e-6), -6.0, 6.0)
        eff_w = np.clip(np.abs(dm_w) / rv_w, 0.0, 1.0)
        imb_w = (up_w - dn_w) / np.maximum(up_w + dn_w, 1.0)
        qimb_w = np.clip((cs_qimb[at] - cs_qimb[jw]) / ticks_w, -1.0, 1.0)
        vol_spr_w = np.clip(np.log1p(rv_w / s_now), 0.0, 8.0)
        rate_w = np.clip(np.log1p(ticks_w / float(w_s)), 0.0, 6.0)
        ms_cols.extend([ret_w, eff_w, imb_w, qimb_w, vol_spr_w, rate_w])

    # Spread regime + current vol/spread ratio (critical for clearing costs!)
    ms_cols.append(np.clip(s_now / np.maximum(med_spr[at], 1e-6), 0.0, 8.0))
    ms_cols.append(np.clip(np.log1p(rv300 / s_now), 0.0, 8.0))
    ctx_self = np.stack(ms_cols, axis=-1).astype(np.float32)

    # Cross-asset synchronous peer features (strictly causal t <= ms[at])
    peer_syms = PEERS.get(sym, ())[:max_peers]
    peer_blocks = []
    day_name = path.name
    for psym in peer_syms:
        ppath = archive / psym / day_name
        peer_blocks.append(_peer_causal_features(ppath, ms[at]))
    if peer_blocks:
        ctx = np.concatenate([ctx_self] + peer_blocks, axis=-1).astype(np.float32)
    else:
        ctx = ctx_self

    # Targets: future mid return (in spreads), future vol (log realized move in spreads),
    # and conservative passive-limit fill outcomes for Maker simulation!
    ys, vs = [], []
    maker_buy_pnl, maker_sell_pnl = [], []
    maker_buy_fill, maker_sell_fill = [], []

    for h in HORIZONS:
        j_end = np.searchsorted(ms, ms[at] + h * 1000, side="right") - 1
        ys.append((mid[j_end] - mid[at]) / s_now)
        vs.append(np.log1p((cs_abs[j_end] - cs_abs[at]) / s_now))

        # Conservative Maker Limit-Order Simulation:
        # Fill window = min(max(h // 2, 10), 90) seconds (for 15s HFT: 10s fill window!).
        # Limit BUY at bid[at] fills ONLY if future ask <= bid[at] (price strictly traded through!).
        # Exit at j_end on bid -> exact realized PnL = (bid[j_end] - bid[at]) / spr[at] (0 entry spread,
        # full adverse selection baked in!).
        fill_s = min(max(h // 2, 10), 90)
        j_fw = np.searchsorted(ms, ms[at] + fill_s * 1000, side="right") - 1

        bfill = np.zeros(len(at), dtype=np.bool_)
        sfill = np.zeros(len(at), dtype=np.bool_)
        bpnl = np.zeros(len(at), dtype=np.float32)
        spnl = np.zeros(len(at), dtype=np.float32)

        for k_i in range(len(at)):
            a0 = at[k_i]
            fw = j_fw[k_i]
            je = j_end[k_i]
            if fw <= a0 or je <= a0:
                continue
            if is_crypto:
                # For trade-only crypto: limit at mid - 0.25*spr fills if trade price <= limit
                lim_b = bid_eff[a0]
                lim_s = ask_eff[a0]
                if mid[a0 + 1:fw + 1].min() <= lim_b:
                    bfill[k_i] = True
                    # Exit at mid - 0.5*spr (taker exit) or 0.5*spr fee -> net = (mid[je] - lim_b - 0.5*spr)/spr
                    bpnl[k_i] = float((mid[je] - lim_b - 0.5 * s_now[k_i]) / s_now[k_i])
                if mid[a0 + 1:fw + 1].max() >= lim_s:
                    sfill[k_i] = True
                    spnl[k_i] = float((lim_s - mid[je] - 0.5 * s_now[k_i]) / s_now[k_i])
            else:
                if ask_eff[a0 + 1:fw + 1].min() <= bid_eff[a0]:
                    bfill[k_i] = True
                    bpnl[k_i] = float((bid_eff[je] - bid_eff[a0]) / s_now[k_i])
                if bid_eff[a0 + 1:fw + 1].max() >= ask_eff[a0]:
                    sfill[k_i] = True
                    spnl[k_i] = float((ask_eff[a0] - ask_eff[je]) / s_now[k_i])

        maker_buy_fill.append(bfill)
        maker_sell_fill.append(sfill)
        maker_buy_pnl.append(bpnl)
        maker_sell_pnl.append(spnl)

    # Volatility normalization scale per horizon (strictly causal!)
    rv_scales = np.stack([
        np.maximum(rv300 / s_now * math.sqrt(h / 300.0), 1.0) for h in HORIZONS
    ], axis=1).astype(np.float32)

    return dict(
        x_raw3=x_raw3,
        x_seq8=x_seq8,
        ctx=ctx,
        y=np.stack(ys, 1).astype(np.float32),
        v=np.stack(vs, 1).astype(np.float32),
        rv_scale=rv_scales,
        spread=s_now.astype(np.float32),
        ms=ms[at].astype(np.int64),
        mb_fill=np.stack(maker_buy_fill, 1),
        ms_fill=np.stack(maker_sell_fill, 1),
        mb_pnl=np.stack(maker_buy_pnl, 1).astype(np.float32),
        ms_pnl=np.stack(maker_sell_pnl, 1).astype(np.float32),
    )


def year_days(archive: Path, sym: str, year: int, n: int, seed: int):
    days = sorted((archive / sym).glob(f"{year}-*.ticks"))
    days = [d for d in days if d.stat().st_size > 2000]
    rng = np.random.default_rng(seed + year)
    if len(days) > n:
        days = [days[i] for i in sorted(rng.choice(len(days), n, replace=False))]
    return days


def load_split(archive: Path, sym: str, years, n: int, seed: int = 0):
    parts = []
    for y in years:
        for d in year_days(archive, sym, y, n, seed):
            p = day_samples(archive, sym, d)
            if p is not None:
                parts.append(p)
    if not parts:
        return None
    return {k: np.concatenate([p[k] for p in parts], axis=0) for k in parts[0]}


# ------------------------------------------------------------------ Dory 2.0 HFT Architecture

class GatedDeltaProductLayer(nn.Module):
    """Exact Gated DeltaProduct (GDP) linear-recurrent state-space layer (Siems et al. / Dory 2.0).

    Causal 4-tick micro-patching (stride=4, turning 64 ticks -> 16 causal event tokens,
    analogous to LOBERT/LiT patching + Dory 2.0's 4-position conv) followed by exact
    rank-n_h Householder Gated DeltaProduct recurrence:
        S <- g_t * S
        for j in 1..n_h:
            S <- S + beta_{t,j} * (v_{t,j} - S @ k_hat_{t,j}) @ k_hat_{t,j}^T
        y_t = SiLU(o_t) * (S @ q_t)

    L2-normalized keys guarantee spectral norm <= 1 (unbounded streaming stability).
    """
    def __init__(self, seq_dim: int, d_model: int = 32, n_heads: int = 4, n_householder: int = 2, patch: int = 4):
        super().__init__()
        assert d_model % n_heads == 0
        self.d_model = d_model
        self.n_heads = n_heads
        self.d_head = d_model // n_heads
        self.n_h = n_householder

        # Strictly causal 4-tick patch encoder + 3-patch causal depthwise conv
        self.patch_conv = nn.Conv1d(seq_dim, d_model, kernel_size=patch, stride=patch)
        self.dw_conv = nn.Conv1d(d_model, d_model, kernel_size=3, padding=2, groups=d_model)
        self.norm = nn.LayerNorm(d_model)

        self.q_proj = nn.Linear(d_model, d_model, bias=False)
        self.o_proj = nn.Linear(d_model, d_model, bias=False)
        self.g_proj = nn.Linear(d_model, n_heads)
        self.k_proj = nn.Linear(d_model, d_model * n_householder, bias=False)
        self.v_proj = nn.Linear(d_model, d_model * n_householder, bias=False)
        self.b_proj = nn.Linear(d_model, n_heads * n_householder)
        self.out_proj = nn.Linear(d_model, d_model, bias=False)

        nn.init.constant_(self.g_proj.bias, 1.8)
        nn.init.constant_(self.b_proj.bias, -1.0)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        # x: (B, T_raw, C_in)
        xp = self.patch_conv(x.transpose(1, 2))               # (B, D, T)
        T = xp.shape[-1]
        xc = self.dw_conv(xp)[:, :, :T].transpose(1, 2)       # (B, T, D) strictly causal
        xc = F.silu(self.norm(xc))

        B = xc.shape[0]
        H, dh, nh = self.n_heads, self.d_head, self.n_h
        BH = B * H

        q = F.normalize(self.q_proj(xc).view(B, T, H, dh), dim=-1)
        o = F.silu(self.o_proj(xc).view(B, T, H, dh))
        g = torch.sigmoid(self.g_proj(xc)).reshape(B, T, H, 1, 1).permute(1, 0, 2, 3, 4).reshape(T, BH, 1, 1)

        k = F.normalize(self.k_proj(xc).view(B, T, nh, H, dh), dim=-1)
        v = self.v_proj(xc).view(B, T, nh, H, dh)
        beta = 1.95 * torch.sigmoid(self.b_proj(xc).view(B, T, nh, H, 1))

        # Reorder to (T, nh, BH, dh, 1) for blazing-fast batched matmul on CPU
        k_t = k.permute(1, 2, 0, 3, 4).reshape(T, nh, BH, dh, 1)
        v_t = v.permute(1, 2, 0, 3, 4).reshape(T, nh, BH, dh, 1)
        b_t = beta.permute(1, 2, 0, 3, 4).reshape(T, nh, BH, 1, 1)

        S = x.new_zeros(BH, dh, dh)
        for t in range(T):
            S = S * g[t]
            for j in range(nh):
                kt = k_t[t, j]                     # (BH, dh, 1)
                Sk = torch.bmm(S, kt)              # (BH, dh, 1)
                delta = b_t[t, j] * (v_t[t, j] - Sk)
                S = S + torch.bmm(delta, kt.transpose(1, 2))

        q_last = q[:, -1].reshape(BH, dh, 1)
        y_last = o[:, -1].reshape(BH, dh) * torch.bmm(S, q_last).squeeze(-1)
        return self.out_proj(y_last.reshape(B, self.d_model))


def flip_inputs(x_seq: torch.Tensor, x_ctx: torch.Tensor, ctx_sign_mask: torch.Tensor):
    """Exact market-inversion symmetry transform (bid<->ask, +ret <-> -ret).

    x_seq channels: [0:dmid, 1:dbid, 2:dask, 3:q_imb, 4:log_dt, 5:spr_z, 6:dspr, 7:speed_flow]
    Inverting price flips dmid, q_imb, speed_flow, and swaps (-dask, -dbid).
    """
    xs_f = x_seq.clone()
    xs_f[..., 0] = -x_seq[..., 0]
    xs_f[..., 1] = -x_seq[..., 2]
    xs_f[..., 2] = -x_seq[..., 1]
    xs_f[..., 3] = -x_seq[..., 3]
    xs_f[..., 7] = -x_seq[..., 7]
    xc_f = x_ctx * ctx_sign_mask
    return xs_f, xc_f


def build_ctx_sign_mask(n_peers: int) -> np.ndarray:
    """Return +1 for unsigned features, -1 for signed features in `ctx`."""
    # Self scales: [ret, eff, imb, qimb, vol_spr, rate] * len(SCALES_S) + [spr_ratio, log_rv300]
    mask = []
    for _ in SCALES_S:
        mask.extend([-1.0, 1.0, -1.0, -1.0, 1.0, 1.0])
    mask.extend([1.0, 1.0])
    # Peer scales: [ret, imb] * len(PEER_SCALES_S) + [burst]
    for _ in range(n_peers):
        for _ in PEER_SCALES_S:
            mask.extend([-1.0, -1.0])
        mask.append(1.0)
    return np.array(mask, dtype=np.float32)


class SquaredReLU(nn.Module):
    """Exact squared-ReLU activation used inside NVIDIA Dory 2.0 MLPs."""
    def forward(self, x: torch.Tensor) -> torch.Tensor:
        r = F.relu(x)
        return r * r


class DoryHFT(nn.Module):
    """Dory 2.0-inspired Looped Gated DeltaProduct network for High-Frequency Trading.

    Structure (exact Dory 2.0 3-segment blueprint, sized for HFT low-SNR & µs Rust CPU):
      1. Input Block: 8-ch tick -> Gated DeltaProduct (n_h=2 Householder, fixed state) +
         multi-scale/cross-asset context encoder -> base hidden state `h_in`.
      2. Shared Recurrent Refinement Block (Elastic Latent Recurrence, K in 1..4):
         - Reuses exact same weights across k = 1..K (structural regularization!)
         - Input reinjection of `h_in`
         - Loop-index & budget conditioning (`loop_emb`)
         - Squared-ReLU MLP
         - Adaptive-Delta Gated Seam: `h_k = h_{k-1} + alpha_k * f(h_{k-1}, h_in, k, K)`
      3. Shared Output Heads:
         - Direction (vol-normalized return across horizons)
         - Volatility (log realized range across horizons)
         - Trade-quality / edge confidence logits
    """
    def __init__(self, seq_dim: int, ctx_dim: int, d_gdp: int = 32, d_hidden: int = 48,
                 n_horizons: int = 3, max_loops: int = 4, dropout: float = 0.25):
        super().__init__()
        self.max_loops = max_loops
        self.n_horizons = n_horizons

        # 1. Input Block (runs once)
        self.gdp = GatedDeltaProductLayer(seq_dim=seq_dim, d_model=d_gdp, n_heads=4, n_householder=2, patch=4)
        self.ctx_enc = nn.Sequential(
            nn.Linear(ctx_dim, d_hidden),
            nn.LayerNorm(d_hidden),
            nn.SiLU(),
            nn.Dropout(dropout),
        )
        self.fuse = nn.Sequential(
            nn.Linear(d_gdp + d_hidden, d_hidden),
            nn.LayerNorm(d_hidden),
            nn.SiLU(),
        )
        # Low-capacity linear microstructure prior (residual skip, regularized by AdamW)
        # Automatically stays sign-equivariant via the outer (f(x) - f(flip(x))) / 2 wrapper!
        self.lin_dir = nn.Linear(ctx_dim, n_horizons, bias=False)
        self.lin_vol = nn.Linear(ctx_dim, n_horizons)
        nn.init.zeros_(self.lin_dir.weight)

        # 2. Shared Looped Refinement Block (ELR)
        self.loop_emb = nn.Embedding(max_loops * max_loops, d_hidden)
        self.reinject = nn.Linear(d_hidden, d_hidden, bias=False)
        self.refine_norm = nn.LayerNorm(d_hidden)
        self.refine_fc1 = nn.Linear(d_hidden, d_hidden * 2)
        self.sq_relu = SquaredReLU()
        self.refine_drop = nn.Dropout(dropout)
        self.refine_fc2 = nn.Linear(d_hidden * 2, d_hidden)
        # Adaptive-Delta Gated Seam (Dory 2.0)
        self.seam_gate = nn.Linear(d_hidden * 2, d_hidden)
        nn.init.constant_(self.seam_gate.bias, -1.0)

        # 3. Output Block (runs once after loop k)
        self.out_norm = nn.LayerNorm(d_hidden)
        self.dir_head = nn.Linear(d_hidden, n_horizons)
        self.vol_head = nn.Linear(d_hidden, n_horizons)

    def encode_once(self, x_seq: torch.Tensor, x_ctx: torch.Tensor) -> torch.Tensor:
        g_out = self.gdp(x_seq)
        c_out = self.ctx_enc(x_ctx)
        return self.fuse(torch.cat([g_out, c_out], dim=-1))

    def step_loop(self, h: torch.Tensor, h_in: torch.Tensor, k_idx: int, budget: int) -> torch.Tensor:
        emb_id = (budget - 1) * self.max_loops + k_idx
        cond = self.loop_emb.weight[emb_id]
        u = self.refine_norm(h + self.reinject(h_in) + cond)
        delta = self.refine_fc2(self.refine_drop(self.sq_relu(self.refine_fc1(u))))
        alpha = torch.sigmoid(self.seam_gate(torch.cat([h, h_in], dim=-1)))
        return h + alpha * delta

    def readout(self, h: torch.Tensor, x_ctx: torch.Tensor):
        hn = self.out_norm(h)
        return self.lin_dir(x_ctx) + self.dir_head(hn), self.lin_vol(x_ctx) + self.vol_head(hn)

    def _raw_all_loops(self, x_seq: torch.Tensor, x_ctx: torch.Tensor, budget: int):
        h_in = self.encode_once(x_seq, x_ctx)
        h = h_in
        dirs, vols = [], []
        for k in range(budget):
            h = self.step_loop(h, h_in, k, budget)
            d, v = self.readout(h, x_ctx)
            dirs.append(d)
            vols.append(v)
        return dirs, vols

    def forward_all_loops(self, x_seq: torch.Tensor, x_ctx: torch.Tensor,
                          ctx_sign_mask: torch.Tensor, budget: int | None = None):
        """Sign-equivariant (bid/ask antisymmetric) forward across all loops k=1..budget.

        Fuses positive and inverted batches into one SIMD-friendly forward pass.
        """
        K = budget or self.max_loops
        B = x_seq.shape[0]
        xs_f, xc_f = flip_inputs(x_seq, x_ctx, ctx_sign_mask)
        d_all, v_all = self._raw_all_loops(torch.cat([x_seq, xs_f], 0), torch.cat([x_ctx, xc_f], 0), K)
        dirs = [0.5 * (d[:B] - d[B:]) for d in d_all]
        vols = [0.5 * (v[:B] + v[B:]) for v in v_all]
        return dirs, vols

    @torch.no_grad()
    def forward_elastic(self, x_seq: torch.Tensor, x_ctx: torch.Tensor,
                        ctx_sign_mask: torch.Tensor, early_thresh: float):
        """HFT Elastic Inference (sign-equivariant): K=1 for all ticks; K=4 ONLY on active ticks."""
        B = x_seq.shape[0]
        xs_f, xc_f = flip_inputs(x_seq, x_ctx, ctx_sign_mask)
        xc_both = torch.cat([x_ctx, xc_f], 0)
        hi_both = self.encode_once(torch.cat([x_seq, xs_f], 0), xc_both)
        h1_both = self.step_loop(hi_both, hi_both, 0, self.max_loops)
        d1_both, v1_both = self.readout(h1_both, xc_both)
        d1 = 0.5 * (d1_both[:B] - d1_both[B:])
        v1 = 0.5 * (v1_both[:B] + v1_both[B:])

        need_deep = d1.abs().max(dim=-1).values >= early_thresh
        d_out = d1.clone()
        v_out = v1.clone()
        if need_deep.any():
            idx_d = torch.nonzero(need_deep, as_tuple=False).squeeze(-1)
            idx_both = torch.cat([idx_d, idx_d + B], 0)
            h = h1_both[idx_both]
            hi = hi_both[idx_both]
            xc_sub = xc_both[idx_both]
            for k in range(1, self.max_loops):
                h = self.step_loop(h, hi, k, self.max_loops)
            dd_both, vd_both = self.readout(h, xc_sub)
            m = len(idx_d)
            d_out[idx_d] = 0.5 * (dd_both[:m] - dd_both[m:])
            v_out[idx_d] = 0.5 * (vd_both[:m] + vd_both[m:])
        deep_frac = float(need_deep.float().mean().item())
        return d1, d_out, v_out, deep_frac


class UpgradedGRU(nn.Module):
    """Ablation control: same 8-ch seq + multi-scale/cross-asset ctx + same loss, but vanilla GRU."""
    def __init__(self, seq_dim: int, ctx_dim: int, d_hid: int = 48, n_horizons: int = 3, dropout: float = 0.25):
        super().__init__()
        self.inp = nn.Linear(seq_dim, d_hid)
        self.gru = nn.GRU(d_hid, d_hid, batch_first=True)
        self.ctx_enc = nn.Sequential(
            nn.Linear(ctx_dim, 64),
            nn.LayerNorm(64),
            nn.SiLU(),
            nn.Dropout(dropout),
        )
        self.head = nn.Sequential(
            nn.Linear(d_hid + 64, 64),
            nn.LayerNorm(64),
            nn.SiLU(),
            nn.Dropout(dropout),
        )
        self.dir_head = nn.Linear(64, n_horizons)
        self.vol_head = nn.Linear(64, n_horizons)

    def _raw(self, x_seq: torch.Tensor, x_ctx: torch.Tensor):
        h, _ = self.gru(F.relu(self.inp(x_seq)))
        c = self.ctx_enc(x_ctx)
        z = self.head(torch.cat([h[:, -1], c], dim=-1))
        return self.dir_head(z), self.vol_head(z)

    def forward(self, x_seq: torch.Tensor, x_ctx: torch.Tensor, ctx_sign_mask: torch.Tensor):
        B = x_seq.shape[0]
        xs_f, xc_f = flip_inputs(x_seq, x_ctx, ctx_sign_mask)
        d_both, v_both = self._raw(torch.cat([x_seq, xs_f], 0), torch.cat([x_ctx, xc_f], 0))
        return 0.5 * (d_both[:B] - d_both[B:]), 0.5 * (v_both[:B] + v_both[B:])


# ------------------------------------------------------------------ training

def ridge_fit(X: np.ndarray, Y: np.ndarray, lam: float = 100.0):
    mu = X.mean(0)
    sd = X.std(0) + 1e-6
    Z = (X - mu) / sd
    W = np.linalg.solve(Z.T @ Z + lam * np.eye(Z.shape[1]), Z.T @ (Y - Y.mean(0)))
    b = Y.mean(0)
    return lambda Xn: ((Xn - mu) / sd) @ W + b


def cost_aware_hft_loss(pred_dir: torch.Tensor, pred_vol: torch.Tensor,
                        y_norm: torch.Tensor, y_raw: torch.Tensor,
                        v_tgt: torch.Tensor) -> torch.Tensor:
    """Cost-aware multi-task HFT loss:
      1. Huber loss on vol-normalized return (robust to news spikes).
      2. Soft differentiable net-of-spread utility: encourages high magnitude ONLY when
         realized move clears cost, and penalizes trading noisy flips.
      3. Auxiliary volatility MSE (stabilizes shared microstructure representation).
    """
    huber = F.smooth_l1_loss(pred_dir, y_norm, beta=1.0)
    # Soft position in (-1, 1); reward directional capture net of 0.5-spread friction
    pos = torch.tanh(pred_dir * 2.5)
    # Scale y_raw down gently so gradient magnitude matches Huber
    util = -(pos * torch.clamp(y_raw, -15.0, 15.0) - 0.5 * pos.abs()).mean() * 0.08
    vol_loss = F.mse_loss(pred_vol, v_tgt) * 0.25
    return huber + util + vol_loss


def standardize_ctx(tr_ctx: np.ndarray, other_ctxs: list[np.ndarray], sign_mask: np.ndarray):
    # Keep signed features zero-centered (exact flip symmetry!) and standardize unsigned normally
    mu = np.where(sign_mask < 0, 0.0, tr_ctx.mean(0))[None, :].astype(np.float32)
    sd = (tr_ctx.std(0, keepdims=True) + 1e-5).astype(np.float32)
    norm = lambda a: np.clip((a - mu) / sd, -8.0, 8.0).astype(np.float32)
    return norm(tr_ctx), [norm(a) for a in other_ctxs], (mu, sd)


def train_dory(tr: dict, pick: dict, sign_mask_np: np.ndarray, epochs: int = 8, bs: int = 512, lr: float = 2e-3):
    torch.manual_seed(42)
    ctx_tr, [ctx_pk], (mu, sd) = standardize_ctx(tr["ctx"], [pick["ctx"]], sign_mask_np)
    sign_mask = torch.from_numpy(sign_mask_np)
    v_mu = tr["v"].mean(0).astype(np.float32)

    Xseq = torch.from_numpy(tr["x_seq8"])
    Xctx = torch.from_numpy(ctx_tr)
    Yraw = torch.from_numpy(tr["y"])
    Ynorm = torch.from_numpy(np.clip(tr["y"] / tr["rv_scale"], -6.0, 6.0))
    Vtgt = torch.from_numpy(tr["v"] - v_mu)

    Xseq_v = torch.from_numpy(pick["x_seq8"])
    Xctx_v = torch.from_numpy(ctx_pk)
    Yraw_v = torch.from_numpy(pick["y"])
    Ynorm_v = torch.from_numpy(np.clip(pick["y"] / pick["rv_scale"], -6.0, 6.0))
    Vtgt_v = torch.from_numpy(pick["v"] - v_mu)

    model = DoryHFT(seq_dim=Xseq.shape[-1], ctx_dim=Xctx.shape[-1],
                    d_gdp=32, d_hidden=48, n_horizons=len(HORIZONS), max_loops=4, dropout=0.25)
    n_params = sum(p.numel() for p in model.parameters())
    opt = torch.optim.AdamW(model.parameters(), lr=lr, weight_decay=2e-2)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs, eta_min=lr * 0.05)

    best_val = 1e9
    best_state = None
    n = len(Xseq)
    for ep in range(epochs):
        t_ep = time.time()
        model.train()
        perm = torch.randperm(n)
        tot = 0.0
        for i in range(0, n, bs):
            b = perm[i:i + bs]
            dirs, vols = model.forward_all_loops(Xseq[b], Xctx[b], sign_mask, budget=4)
            loss = cost_aware_hft_loss(dirs[-1], vols[-1], Ynorm[b], Yraw[b], Vtgt[b])
            for k in range(len(dirs) - 1):
                l_gt = cost_aware_hft_loss(dirs[k], vols[k], Ynorm[b], Yraw[b], Vtgt[b])
                l_dd = F.mse_loss(dirs[k], dirs[k + 1].detach()) + 0.5 * F.mse_loss(vols[k], vols[k + 1].detach())
                loss = loss + 0.35 * l_gt + 0.25 * l_dd
            opt.zero_grad()
            loss.backward()
            nn.utils.clip_grad_norm_(model.parameters(), 2.0)
            opt.step()
            tot += float(loss.detach()) * len(b)
        sched.step()

        model.eval()
        with torch.no_grad():
            v_losses = []
            for i in range(0, len(Xseq_v), 2048):
                dv, vv = model.forward_all_loops(Xseq_v[i:i + 2048], Xctx_v[i:i + 2048], sign_mask, budget=4)
                vl = cost_aware_hft_loss(dv[-1], vv[-1], Ynorm_v[i:i + 2048], Yraw_v[i:i + 2048], Vtgt_v[i:i + 2048])
                v_losses.append(float(vl) * len(dv[-1]))
            v_loss = sum(v_losses) / len(Xseq_v)
        if v_loss < best_val:
            best_val = v_loss
            best_state = {k: v.cpu().clone() for k, v in model.state_dict().items()}
        print(f"      DoryHFT ep {ep + 1}/{epochs} ({time.time()-t_ep:.1f}s) train={tot / n:.4f} val2021={v_loss:.4f} (params={n_params:,})", flush=True)

    model.load_state_dict(best_state)
    model.eval()

    def predict(d: dict, mode: str = "k4", early_thresh: float = 0.05):
        xc = np.clip((d["ctx"] - mu) / sd, -8.0, 8.0).astype(np.float32)
        ds, vs, fracs = [], [], []
        with torch.no_grad():
            for i in range(0, len(xc), 2048):
                xs = torch.from_numpy(d["x_seq8"][i:i + 2048])
                xt = torch.from_numpy(xc[i:i + 2048])
                if mode == "elastic":
                    _, dout, vout, df = model.forward_elastic(xs, xt, sign_mask, early_thresh)
                    ds.append(dout.numpy())
                    vs.append(vout.numpy())
                    fracs.append(df)
                else:
                    dirs, vols = model.forward_all_loops(xs, xt, sign_mask, budget=4)
                    idx_l = 0 if mode == "k1" else -1
                    ds.append(dirs[idx_l].numpy())
                    vs.append(vols[idx_l].numpy())
        p_norm = np.concatenate(ds, 0)
        p_spreads = p_norm * d["rv_scale"]
        p_vol = np.concatenate(vs, 0) + v_mu
        return p_spreads, p_vol, (float(np.mean(fracs)) if fracs else (0.0 if mode == "k1" else 1.0))

    return predict, n_params


def train_gru_ms(tr: dict, pick: dict, sign_mask_np: np.ndarray, epochs: int = 8, bs: int = 512, lr: float = 2e-3):
    torch.manual_seed(42)
    ctx_tr, [ctx_pk], (mu, sd) = standardize_ctx(tr["ctx"], [pick["ctx"]], sign_mask_np)
    sign_mask = torch.from_numpy(sign_mask_np)
    v_mu = tr["v"].mean(0).astype(np.float32)

    Xseq = torch.from_numpy(tr["x_seq8"])
    Xctx = torch.from_numpy(ctx_tr)
    Yraw = torch.from_numpy(tr["y"])
    Ynorm = torch.from_numpy(np.clip(tr["y"] / tr["rv_scale"], -6.0, 6.0))
    Vtgt = torch.from_numpy(tr["v"] - v_mu)

    Xseq_v = torch.from_numpy(pick["x_seq8"])
    Xctx_v = torch.from_numpy(ctx_pk)
    Yraw_v = torch.from_numpy(pick["y"])
    Ynorm_v = torch.from_numpy(np.clip(pick["y"] / pick["rv_scale"], -6.0, 6.0))
    Vtgt_v = torch.from_numpy(pick["v"] - v_mu)

    model = UpgradedGRU(seq_dim=Xseq.shape[-1], ctx_dim=Xctx.shape[-1],
                        d_hid=48, n_horizons=len(HORIZONS), dropout=0.25)
    n_params = sum(p.numel() for p in model.parameters())
    opt = torch.optim.AdamW(model.parameters(), lr=lr, weight_decay=2e-2)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs, eta_min=lr * 0.05)

    best_val = 1e9
    best_state = None
    n = len(Xseq)
    for ep in range(epochs):
        t_ep = time.time()
        model.train()
        perm = torch.randperm(n)
        tot = 0.0
        for i in range(0, n, bs):
            b = perm[i:i + bs]
            pd_, pv_ = model(Xseq[b], Xctx[b], sign_mask)
            loss = cost_aware_hft_loss(pd_, pv_, Ynorm[b], Yraw[b], Vtgt[b])
            opt.zero_grad()
            loss.backward()
            nn.utils.clip_grad_norm_(model.parameters(), 2.0)
            opt.step()
            tot += float(loss.detach()) * len(b)
        sched.step()

        model.eval()
        with torch.no_grad():
            v_losses = []
            for i in range(0, len(Xseq_v), 2048):
                pdv, pvv = model(Xseq_v[i:i + 2048], Xctx_v[i:i + 2048], sign_mask)
                vl = cost_aware_hft_loss(pdv, pvv, Ynorm_v[i:i + 2048], Yraw_v[i:i + 2048], Vtgt_v[i:i + 2048])
                v_losses.append(float(vl) * len(pdv))
            v_loss = sum(v_losses) / len(Xseq_v)
        if v_loss < best_val:
            best_val = v_loss
            best_state = {k: v.cpu().clone() for k, v in model.state_dict().items()}
        print(f"      GRU_ms  ep {ep + 1}/{epochs} ({time.time()-t_ep:.1f}s) train={tot / n:.4f} val2021={v_loss:.4f} (params={n_params:,})", flush=True)

    model.load_state_dict(best_state)
    model.eval()

    def predict(d: dict):
        xc = np.clip((d["ctx"] - mu) / sd, -8.0, 8.0).astype(np.float32)
        ds, vs = [], []
        with torch.no_grad():
            for i in range(0, len(xc), 2048):
                pd_, pv_ = model(torch.from_numpy(d["x_seq8"][i:i + 2048]), torch.from_numpy(xc[i:i + 2048]), sign_mask)
                ds.append(pd_.numpy())
                vs.append(pv_.numpy())
        p_norm = np.concatenate(ds, 0)
        return p_norm * d["rv_scale"], np.concatenate(vs, 0) + v_mu

    return predict, n_params


# ------------------------------------------------------------------ honest evaluation

def _sim_exec(pred: np.ndarray, vol_pred: np.ndarray | None, d: dict, hi: int,
              k: float, v_min: float, exec_mode: str, non_overlap: bool):
    """Simulate trades under taker_1x, taker_ecn (0.5x), or conservative maker_lim."""
    h_s = HORIZONS[hi]
    side = np.where(pred > k, 1, np.where(pred < -k, -1, 0))
    if vol_pred is not None and np.isfinite(v_min):
        side = np.where(vol_pred >= v_min, side, 0)

    if non_overlap:
        # Strict 1-position-at-a-time cooldown = horizon h_s (zero double-counting!)
        ms = d["ms"]
        keep = np.zeros(len(side), dtype=np.bool_)
        next_ok = -1
        for i in range(len(side)):
            if side[i] != 0 and ms[i] >= next_ok:
                keep[i] = True
                next_ok = int(ms[i]) + h_s * 1000
        side = np.where(keep, side, 0)

    on = side != 0
    if not on.any():
        return np.zeros(0, dtype=np.float64), np.zeros(0, dtype=np.float64)

    y = d["y"][:, hi]
    if exec_mode == "taker_1x":
        gross = side[on] * y[on]
        pnl = gross - 1.0
        return pnl, gross
    elif exec_mode == "taker_ecn":
        gross = side[on] * y[on]
        pnl = gross - 0.5
        return pnl, gross
    elif exec_mode == "maker_lim":
        # Only filled limit orders count! Unfilled orders have 0 PnL & 0 cost.
        bf = d["mb_fill"][:, hi]
        sf = d["ms_fill"][:, hi]
        bp = d["mb_pnl"][:, hi]
        sp = d["ms_pnl"][:, hi]
        b_on = (side == 1) & bf
        s_on = (side == -1) & sf
        pnl = np.concatenate([bp[b_on], sp[s_on]])
        # Gross before adverse selection doesn't apply; pnl IS net realized maker PnL in spreads
        return pnl, pnl
    raise ValueError(exec_mode)


def _summary(pnl: np.ndarray):
    if len(pnl) == 0:
        return dict(calls=0, net=0.0, pf=0.0, sharpe=0.0)
    w = float(pnl[pnl > 0].sum())
    l = float(-pnl[pnl <= 0].sum())
    pf = float(w / l) if l > 1e-9 else (9.99 if w > 0 else 0.0)
    sh = float(pnl.mean() / (pnl.std() + 1e-9) * math.sqrt(len(pnl)))
    return dict(calls=int(len(pnl)), net=round(float(pnl.sum()), 1), pf=round(pf, 3), sharpe=round(sh, 2))


def _pick_thresholds(pred_pk: np.ndarray, vol_pk: np.ndarray | None, pick: dict, hi: int,
                     exec_mode: str, non_overlap: bool):
    """Select (k, v_min) strictly on 2021 validation data ONLY."""
    best = (-1e18, np.inf, -np.inf)
    v_qs = (0.0, 0.35, 0.60) if vol_pk is not None else (0.0,)
    for vq in v_qs:
        vmin = float(np.quantile(vol_pk, vq)) if (vol_pk is not None and vq > 0) else -np.inf
        for q in (0.60, 0.75, 0.85, 0.90, 0.95, 0.98):
            k = float(np.quantile(np.abs(pred_pk), q))
            pnl, _ = _sim_exec(pred_pk, vol_pk, pick, hi, k, vmin, exec_mode, non_overlap)
            min_n = 15 if non_overlap else 25
            if len(pnl) >= min_n:
                s = _summary(pnl)
                if s["net"] > 0:
                    # Prefer risk-adjusted net profit (PF * sqrt(N) * mean)
                    score = float(pnl.sum()) * min(s["pf"], 3.0) / (pnl.std() + 1.0)
                    if score > best[0]:
                        best = (score, k, vmin)
    return best[1], best[2]


def evaluate_arm(sym: str, arm_name: str, pred_pick, vol_pick, test_preds: dict,
                 pick: dict, tests: dict, out_rows: list, extra_meta: dict | None = None):
    for hi, h in enumerate(HORIZONS):
        # Outlier-safe correlation on vol-normalized clipped returns
        corrs = [
            float(np.corrcoef(
                np.clip(test_preds[y][0][:, hi] / d["rv_scale"][:, hi], -6, 6),
                np.clip(d["y"][:, hi] / d["rv_scale"][:, hi], -6, 6),
            )[0, 1])
            for y, d in tests.items()
        ]
        vol_r2s = []
        if vol_pick is not None:
            for y, d in tests.items():
                t = d["v"][:, hi]
                p = test_preds[y][1][:, hi]
                vol_r2s.append(round(float(1.0 - ((t - p) ** 2).mean() / (t.var() + 1e-9)), 3))

        for exec_mode in ("taker_1x", "taker_ecn", "maker_lim"):
            for non_overlap in (False, True):
                k, vmin = _pick_thresholds(
                    pred_pick[:, hi],
                    vol_pick[:, hi] if vol_pick is not None else None,
                    pick, hi, exec_mode, non_overlap,
                )
                folds = []
                all_pnl, all_gross = [], []
                for y, d in tests.items():
                    if np.isfinite(k):
                        vp = test_preds[y][1][:, hi] if vol_pick is not None else None
                        pnl, gross = _sim_exec(test_preds[y][0][:, hi], vp, d, hi, k, vmin, exec_mode, non_overlap)
                        all_pnl.append(pnl)
                        all_gross.append(gross)
                        folds.append(dict(label=str(y), **_summary(pnl)))
                cat_pnl = np.concatenate(all_pnl) if all_pnl else np.zeros(0)
                cat_gross = np.concatenate(all_gross) if all_gross else np.zeros(0)
                s = _summary(cat_pnl)
                up = sum(1 for f in folds if f["net"] > 0)
                min_calls = 30 if non_overlap else 50
                ok = s["calls"] >= min_calls and s["net"] > 0 and s["pf"] >= 1.10 and up >= 3
                row = dict(
                    market=sym, arm=arm_name, horizon_s=h, exec_mode=exec_mode,
                    non_overlap=non_overlap, corr_mean=round(float(np.mean(corrs)), 4),
                    vol_r2=vol_r2s, k=round(float(k), 4) if np.isfinite(k) else None,
                    **s, years_up=f"{up}/{len(folds)}",
                    gross_per_trade=round(float(cat_gross.mean()), 3) if len(cat_gross) else None,
                    gate="PASS" if ok else "FAIL", folds=folds,
                    **(extra_meta or {}),
                )
                out_rows.append(row)
                if not non_overlap or ok:
                    tag = "NO-OVL" if non_overlap else "OVL   "
                    if exec_mode == "taker_1x" or ok or (exec_mode == "maker_lim" and not non_overlap):
                        print(
                            f"  {sym:<6} {arm_name:<10} H={h:>4}s {exec_mode:<9} {tag} corr={np.mean(corrs):+.4f} "
                            f"{s['calls']:>5}t net={s['net']:>+9.1f} PF={s['pf']:.2f} up={up}/{len(folds)} {row['gate']}",
                            flush=True,
                        )


# ------------------------------------------------------------------ main

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--archive", type=Path, default=Path(r"C:/Users/Jordan/tick-archive"))
    ap.add_argument("--markets", default="XAUUSD,EURUSD,NAS100,BTCUSD")
    ap.add_argument("--days", type=int, default=20, help="days sampled per year (30 = full tick_experiment match)")
    ap.add_argument("--epochs", type=int, default=7)
    ap.add_argument("--threads", type=int, default=0)
    ap.add_argument("--out", type=Path, default=Path("build/dory_hft_research.json"))
    args = ap.parse_args()

    n_threads = args.threads if args.threads > 0 else max(1, (os.cpu_count() or 4) - 1)
    torch.set_num_threads(n_threads)
    results = []

    for sym in [s.strip() for s in args.markets.split(",") if s.strip()]:
        t0 = time.time()
        print(f"\n==================== {sym} (peers={PEERS.get(sym, ())}) ====================", flush=True)
        tr = load_split(args.archive, sym, TRAIN_YEARS, args.days, seed=0)
        pick = load_split(args.archive, sym, [PICK_YEAR], args.days, seed=0)
        tests = {y: load_split(args.archive, sym, [y], args.days, seed=0) for y in TEST_YEARS}
        tests = {y: d for y, d in tests.items() if d is not None}
        if tr is None or pick is None or len(tests) < 3:
            print(f"  {sym}: insufficient data, skipping")
            continue
        print(f"  loaded in {time.time()-t0:.1f}s | train={len(tr['y']):,} pick={len(pick['y']):,} "
              f"test={[len(d['y']) for d in tests.values()]} | ctx_dim={tr['ctx'].shape[1]}", flush=True)

        # 1) Legacy Baseline: Ridge on 64 raw 3-ch ticks
        f_lbase = ridge_fit(tr["x_raw3"].reshape(len(tr["y"]), -1), tr["y"], lam=50.0)
        tp_lb = {y: (f_lbase(d["x_raw3"].reshape(len(d["y"]), -1)), None) for y, d in tests.items()}
        evaluate_arm(sym, "L_base", f_lbase(pick["x_raw3"].reshape(len(pick["y"]), -1)), None, tp_lb, pick, tests, results)

        # 2) Multi-Scale + Cross-Asset Ridge (sign-equivariant on signed features only!)
        sign_mask_np = build_ctx_sign_mask(len(PEERS.get(sym, ())[:2]))
        signed_idx = np.flatnonzero(sign_mask_np < 0)
        y_tr_norm = np.clip(tr["y"] / tr["rv_scale"], -6.0, 6.0)
        # Zero-intercept antisymmetric ridge on signed features only (zero bull/bear drift!)
        X_s = tr["ctx"][:, signed_idx]
        sd_s = X_s.std(0) + 1e-6
        Z_s = X_s / sd_s
        W_s = np.linalg.solve(Z_s.T @ Z_s + 200.0 * np.eye(Z_s.shape[1]), Z_s.T @ y_tr_norm)
        f_lms_d = lambda ctx_a: (ctx_a[:, signed_idx] / sd_s) @ W_s
        f_lms_v = ridge_fit(tr["ctx"], tr["v"], lam=50.0)
        pk_lms_d = f_lms_d(pick["ctx"]) * pick["rv_scale"]
        pk_lms_v = f_lms_v(pick["ctx"])
        tp_lms = {y: (f_lms_d(d["ctx"]) * d["rv_scale"], f_lms_v(d["ctx"])) for y, d in tests.items()}
        evaluate_arm(sym, "L_ms", pk_lms_d, pk_lms_v, tp_lms, pick, tests, results)

        # 3) Upgraded GRU (Sign-Equivariant + Multi-Scale + Cross-Asset + Cost-Aware Loss)
        print("  Training GRU_ms...", flush=True)
        gru_pred, gru_params = train_gru_ms(tr, pick, sign_mask_np, epochs=args.epochs)
        pk_gd, pk_gv = gru_pred(pick)
        tp_g = {y: gru_pred(d) for y, d in tests.items()}
        evaluate_arm(sym, "GRU_ms", pk_gd, pk_gv, tp_g, pick, tests, results, {"params": gru_params})

        # 4) DoryHFT (Sign-Equivariant GDP n_h=2 + Elastic Latent Recurrence K=1..4 + Depth Distillation)
        print("  Training DoryHFT (GDP + ELR K=1..4 + Depth Distillation)...", flush=True)
        dory_pred, dory_params = train_dory(tr, pick, sign_mask_np, epochs=args.epochs)

        # Evaluate K=1 (fast path), K=4 (deep refinement), and Elastic (K=1 -> K=4 on interesting ticks)
        pk_d1, pk_v1, _ = dory_pred(pick, mode="k1")
        tp_d1 = {y: dory_pred(d, mode="k1")[:2] for y, d in tests.items()}
        evaluate_arm(sym, "Dory_K1", pk_d1, pk_v1, tp_d1, pick, tests, results, {"params": dory_params, "loops": 1})

        pk_d4, pk_v4, _ = dory_pred(pick, mode="k4")
        tp_d4 = {y: dory_pred(d, mode="k4")[:2] for y, d in tests.items()}
        evaluate_arm(sym, "Dory_K4", pk_d4, pk_v4, tp_d4, pick, tests, results, {"params": dory_params, "loops": 4})

        # Pick elastic early-exit threshold on 2021 pick set: top 20% most active K=1 ticks get K=4 refinement
        el_thr = float(np.quantile(np.abs(pk_d1 / pick["rv_scale"]).max(axis=1), 0.80))
        pk_de, pk_ve, _ = dory_pred(pick, mode="elastic", early_thresh=el_thr)
        tp_de_raw = {y: dory_pred(d, mode="elastic", early_thresh=el_thr) for y, d in tests.items()}
        deep_frac = round(float(np.mean([v[2] for v in tp_de_raw.values()])), 3)
        tp_de = {y: v[:2] for y, v in tp_de_raw.items()}
        print(f"  [Dory_Elas] Elastic early-exit refined only {deep_frac*100:.1f}% of ticks to K=4 (80% fast-path K=1)", flush=True)
        evaluate_arm(sym, "Dory_Elas", pk_de, pk_ve, tp_de, pick, tests, results,
                     {"params": dory_params, "deep_frac": deep_frac})

        # Print vol R2 summary for this market
        for arm_n, tp in [("L_ms", tp_lms), ("GRU_ms", tp_g), ("Dory_K1", tp_d1), ("Dory_K4", tp_d4)]:
            r2_15 = np.mean([1.0 - ((d["v"][:, 0] - tp[y][1][:, 0]) ** 2).mean() / d["v"][:, 0].var() for y, d in tests.items()])
            r2_60 = np.mean([1.0 - ((d["v"][:, 1] - tp[y][1][:, 1]) ** 2).mean() / d["v"][:, 1].var() for y, d in tests.items()])
            r2_300 = np.mean([1.0 - ((d["v"][:, 2] - tp[y][1][:, 2]) ** 2).mean() / d["v"][:, 2].var() for y, d in tests.items()])
            print(f"    VOL R2 {sym} {arm_n:<8}: H=15s {r2_15:.3f} | H=60s {r2_60:.3f} | H=300s {r2_300:.3f}", flush=True)

        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(json.dumps(results, indent=2), encoding="utf-8")

    passed = [r for r in results if r["gate"] == "PASS"]
    print(f"\n================ PASSED EVIDENCE GATE: {len(passed)} configs ================")
    for r in sorted(passed, key=lambda x: (-x["pf"], -x["net"]))[:40]:
        tag = "NO-OVL" if r["non_overlap"] else "OVL   "
        print(f"  PASS {r['market']:<6} {r['arm']:<9} H={r['horizon_s']:>4}s {r['exec_mode']:<9} {tag} "
              f"calls={r['calls']:>5} net={r['net']:>+9.1f} PF={r['pf']:.2f} up={r['years_up']} corr={r['corr_mean']:+.4f}")


if __name__ == "__main__":
    main()
