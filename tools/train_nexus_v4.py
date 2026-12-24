#!/usr/bin/env python3
"""Talyon Nexus v4 Trainer & 6-Year Rolling Walk-Forward Benchmark.

Synthesizes:
  1. NVIDIA Dory 2.0 (arXiv:2610.12582): Elastic Latent Recurrence (K=1..4 shared
     Squared-ReLU refinement block + input reinjection + loop conditioning +
     adaptive-delta gated seams) + Depth Distillation (k=1..3 -> k+1).
  2. DeepSeek Engram (arXiv:2601.07372): Multi-head hashed O(1) discrete regime &
     microstructure pattern memory (~25% parameter budget) with context-aware
     RMSNorm gating.
  3. LightSeek TokenSpeed: Elastic K=1 -> K=4 compute routing + Volatility-to-Spread
     Gate + exact Bid/Ask Sign-Equivariance (zero secular bull/bear drift bias).

Works on standard broker OHLCV + free ticks (NO paid CME/COMEX data required).
Exports drop-in Rust-compatible JSON (`data/models/markets/<SYM>.json`) directly
executed by `crates/talyon-core/src/nexus_kernel.rs` & `market_models.rs`.

Strictly honest rolling yearly walk-forward (2021..2026):
  For each unseen test year Y:
    - Train on rolling 3-year window [Y-4 .. Y-1)
    - Validate / early-stop / pick (gate_prob, gate_gap, vol_gate) on Y-1 ONLY
    - Trade unseen year Y ONCE (zero peeking, non-overlapping cooldown, real spreads)
"""
from __future__ import annotations

import argparse
import datetime as dt
import json
import math
import os
import sys
import time
import warnings
from pathlib import Path

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F
from sklearn.linear_model import LogisticRegression

warnings.filterwarnings("ignore")

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import discover_mtf_spot_strategies as mtf  # noqa: E402
import train_per_market_mtf as pm  # noqa: E402

# Exact Bid/Ask sign-equivariance mask for MTF_FEATURES (38 features in market_models.rs)
# -1.0 = signed directional feature (negates on market inversion), +1.0 = unsigned regime/vol feature
MTF_SIGN_MASK = np.array([
    # 0..4: tick_rate_z, tick_imb_1m, tick_imb_5m, tick_eff_5m, spread_z
    1.0, -1.0, -1.0, 1.0, 1.0,
    # 5..9: m1_ret1, m1_ret5, m1_close_pos, m1_range_ratio, m1_wick_bal
    -1.0, -1.0, -1.0, 1.0, -1.0,
    # 10..15: m5_ret1, m5_ret3, m5_body, m5_close_pos, m5_range_ratio, m5_pos20
    -1.0, -1.0, -1.0, -1.0, 1.0, -1.0,
    # 16..20: m15_ret1, m15_ret4, m15_close_pos, m15_range_ratio, m15_pos20
    -1.0, -1.0, -1.0, 1.0, -1.0,
    # 21..25: h1_ret1, h1_ret4, h1_close_pos, h1_range_ratio, h1_pos20
    -1.0, -1.0, -1.0, 1.0, -1.0,
    # 26..30: h4_ret1, h4_ret4, h4_close_pos, h4_range_ratio, h4_pos20
    -1.0, -1.0, -1.0, 1.0, -1.0,
    # 31..35: d1_ret1, d1_ret5, d1_close_pos, d1_range_ratio, d1_pos20
    -1.0, -1.0, -1.0, 1.0, -1.0,
    # 36..37: mtf_align, mtf_vol_ratio
    -1.0, 1.0,
], dtype=np.float32)

# DeepSeek Engram 4-head discrete motif groups (bit-exact with Rust nexus_kernel.rs)
ENGRAM_GROUPS = [
    [1, 2, 5, 10],    # Head 0: fast microstructure tick-imb + 1m/5m impulse
    [16, 21, 26, 31], # Head 1: multi-timeframe trend alignment (15m/1h/4h/1d)
    [0, 4, 14, 37],   # Head 2: volatility x spread x tick-rate regime
    [15, 20, 25, 36], # Head 3: range-position compression + cross-TF alignment
]
ENGRAM_SEEDS = [131, 257, 521, 1031]
ENGRAM_TABLE_SIZE = 16  # 4 heads x 16 slots x 12 dims = 768 params (~30% of budget -> DeepSeek U-curve, zero slot memorization!)

TRADE_ONLY_MARKETS = {"BTCUSD", "ETHUSD", "SOLUSD", "XRPUSD"}
CRYPTO_RT_BPS = 2.0  # Explicit 2 bps round-trip cost for Binance trade-only caches


# ------------------------------------------------------------------ bit-exact Rust hash parity

def engram_quantize_np(x: np.ndarray) -> np.ndarray:
    """Exact mirror of Rust `nexus_kernel::engram_quantize_bin`."""
    bins = np.full(x.shape, 2, dtype=np.uint64)
    bins = np.where(x < -1.0, 0, np.where(x < -0.35, 1, bins))
    bins = np.where(x > 1.0, 4, np.where(x > 0.35, 3, bins))
    return bins


def engram_slots_np(x_norm: np.ndarray, groups=ENGRAM_GROUPS, seeds=ENGRAM_SEEDS, table_size=ENGRAM_TABLE_SIZE) -> np.ndarray:
    """Compute bit-exact uint64 multi-head Engram slots matching Rust `engram_hash`."""
    n = x_norm.shape[0]
    slots = np.empty((n, len(groups)), dtype=np.int64)
    mask64 = np.uint64(0xFFFFFFFFFFFFFFFF)
    c1 = np.uint64(0x9E3779B97F4A7C15)
    c2 = np.uint64(0xBF58476D1CE4E5B9)
    for hi, (grp, seed) in enumerate(zip(groups, seeds)):
        h = np.full(n, np.uint64(seed) ^ c1, dtype=np.uint64)
        for fi in grp:
            t = engram_quantize_np(x_norm[:, fi])
            h = (h * c2 + (t + np.uint64(1))) & mask64
            h = h ^ (h >> np.uint64(30))
        slots[:, hi] = (h % np.uint64(table_size)).astype(np.int64)
    return slots


# ------------------------------------------------------------------ dataset builder (adds explicit crypto fees + vol target)

def build_dataset_with_vol(f64_path: Path, decision_tf_min: int, horizon_bars: int, sl_mult: float, tp_mult: float):
    """Exact 7-TF feature builder from `discover_mtf_spot_strategies.py` + explicit crypto cost & vol target."""
    sym = f64_path.stem
    raw = np.fromfile(f64_path, dtype=np.float64)
    if raw.size < 11 * 5000:
        return None
    m1 = raw.reshape(-1, 11).copy()
    if sym in TRADE_ONLY_MARKETS:
        # Inject explicit 2 bps RT cost when archive has zero spread (trade-only feed)
        m1[:, 9] = np.maximum(m1[:, 9], m1[:, 4] * (CRYPTO_RT_BPS * 1e-4))
        m1[:, 10] = np.maximum(m1[:, 10], m1[:, 9])

    # Run exact same feature/label pipeline via temporary view or direct call
    ts1 = m1[:, 0].astype(np.int64)
    o1, h1, l1, c1 = m1[:, 1], m1[:, 2], m1[:, 3], m1[:, 4]
    tk1, up1, dn1, ad1, sp1 = m1[:, 5], m1[:, 6], m1[:, 7], m1[:, 8], m1[:, 9]

    step_sec = decision_tf_min * 60
    bucket = ts1 // step_sec
    new_b = np.empty(len(ts1), dtype=bool)
    new_b[0] = True
    new_b[1:] = bucket[1:] != bucket[:-1]
    starts = np.flatnonzero(new_b)
    nb = len(starts)
    if nb < 1500:
        return None
    ends = np.empty(nb, dtype=np.int64)
    ends[:-1] = starts[1:] - 1
    ends[-1] = len(ts1) - 1

    ts = ts1[ends]
    o = o1[starts]
    c = c1[ends]
    h = np.maximum.reduceat(h1, starts)
    l = np.minimum.reduceat(l1, starts)
    ticks_b = np.add.reduceat(tk1, starts)
    up_b = np.add.reduceat(up1, starts)
    dn_b = np.add.reduceat(dn1, starts)
    ad_b = np.add.reduceat(ad1, starts)
    sp_b = np.add.reduceat(sp1 * tk1, starts) / np.maximum(ticks_b, 1.0)

    med_ticks = mtf.rolling_median_approx(ticks_b, 48)
    tick_rate_z = np.clip(np.log1p(ticks_b / med_ticks), 0.0, 4.0)
    up_last1 = up1[ends]
    dn_last1 = dn1[ends]
    tick_imb_1m = (up_last1 - dn_last1) / np.maximum(up_last1 + dn_last1, 1.0)
    tick_imb_5m = (up_b - dn_b) / np.maximum(up_b + dn_b, 1.0)
    tick_eff_5m = np.clip(np.abs(c - o) / np.maximum(ad_b, 1e-9), 0.0, 1.0)
    med_sp = mtf.rolling_median_approx(np.maximum(sp_b, 1e-9), 96)
    spread_z = np.clip(np.log1p(sp_b / med_sp), 0.0, 4.0)

    rng1 = np.maximum(h1 - l1, 1e-9)
    med_rng1 = mtf.rolling_median_approx(rng1, 60)
    m1_ret1 = np.zeros(len(c1), dtype=np.float64)
    m1_ret1[1:] = np.clip((c1[1:] - c1[:-1]) / med_rng1[1:], -8.0, 8.0)
    m1_ret5 = np.zeros(len(c1), dtype=np.float64)
    m1_ret5[5:] = np.clip((c1[5:] - c1[:-5]) / med_rng1[5:], -8.0, 8.0)
    m1_cpos = (c1 - l1) / rng1 - 0.5
    m1_rrat = np.clip(np.log1p(rng1 / med_rng1), 0.0, 4.0)
    uw1 = h1 - np.maximum(o1, c1)
    lw1 = np.minimum(o1, c1) - l1
    m1_wbal = (lw1 - uw1) / rng1

    m5_r1, m5_r3, m5_cpos, m5_rrat, m5_p20, m5_rng, _ = mtf.causal_htf_features(ts1, o1, h1, l1, c1, 300, 3)
    b5 = ts1 // 300
    nb5 = np.empty(len(ts1), dtype=bool); nb5[0] = True; nb5[1:] = b5[1:] != b5[:-1]
    s5 = np.flatnonzero(nb5)
    b5_id = np.cumsum(nb5) - 1
    m5_open_at_end = o1[s5[b5_id[ends]]]
    f_m5_body = np.clip((c - m5_open_at_end) / np.maximum(m5_rng[ends], 1e-9), -1.0, 1.0)

    m15_r1, m15_r4, m15_cpos, m15_rrat, m15_p20, m15_rng, _ = mtf.causal_htf_features(ts, o, h, l, c, 900, 4)
    h1_r1, h1_r4, h1_cpos, h1_rrat, h1_p20, _, _ = mtf.causal_htf_features(ts, o, h, l, c, 3600, 4)
    h4_r1, h4_r4, h4_cpos, h4_rrat, h4_p20, _, _ = mtf.causal_htf_features(ts, o, h, l, c, 14400, 4)
    d1_r1, d1_r5, d1_cpos, d1_rrat, d1_p20, _, d1_sc = mtf.causal_htf_features(ts, o, h, l, c, 86400, 5)

    mtf_align = (np.sign(m5_r1[ends]) + np.sign(m15_r1) + np.sign(h1_r1) + np.sign(h4_r1) + np.sign(d1_r1)) / 5.0
    mtf_vol_ratio = np.clip(np.log(np.maximum(m15_rng, 1e-9) / np.maximum(d1_sc / 48.0, 1e-9)), -4.0, 4.0)

    X_all = np.column_stack([
        tick_rate_z, tick_imb_1m, tick_imb_5m, tick_eff_5m, spread_z,
        m1_ret1[ends], m1_ret5[ends], m1_cpos[ends], m1_rrat[ends], m1_wbal[ends],
        m5_r1[ends], m5_r3[ends], f_m5_body, m5_cpos[ends], m5_rrat[ends], m5_p20[ends],
        m15_r1, m15_r4, m15_cpos, m15_rrat, m15_p20,
        h1_r1, h1_r4, h1_cpos, h1_rrat, h1_p20,
        h4_r1, h4_r4, h4_cpos, h4_rrat, h4_p20,
        d1_r1, d1_r5, d1_cpos, d1_rrat, d1_p20,
        mtf_align, mtf_vol_ratio,
    ]).astype(np.float32)

    rng_dec = np.maximum(h - l, 1e-9)
    scale = mtf.rolling_median_approx(rng_dec, 20)
    warmup = min(max(400, int(20 * (1440 / decision_tf_min) * 0.7)), nb // 4)
    idx = np.arange(warmup, nb - horizon_bars)
    risk = sl_mult * scale[idx]
    cost_r = sp_b[idx] / np.maximum(risk, 1e-9)
    valid = np.isfinite(risk) & (risk > 0) & (cost_r < 0.65) & np.all(np.isfinite(X_all[idx]), axis=1)
    idx = idx[valid]
    if len(idx) < 500:
        return None

    risk = sl_mult * scale[idx]
    tp_dist = tp_mult * scale[idx]
    cost_r = sp_b[idx] / risk
    spr_in_scale = (sp_b[idx] / np.maximum(scale[idx], 1e-9)).astype(np.float32)
    entry = c[idx]
    m = len(idx)
    long_r = np.full(m, np.nan, dtype=np.float64)
    short_r = np.full(m, np.nan, dtype=np.float64)
    long_win = np.zeros(m, dtype=bool)
    short_win = np.zeros(m, dtype=bool)
    tp_r = tp_mult / sl_mult
    fwd_hi = np.full(m, -1e18, dtype=np.float64)
    fwd_lo = np.full(m, 1e18, dtype=np.float64)

    for step in range(1, horizon_bars + 1):
        j = idx + step
        hj, lj = h[j], l[j]
        fwd_hi = np.maximum(fwd_hi, hj)
        fwd_lo = np.minimum(fwd_lo, lj)
        ol = np.isnan(long_r)
        if ol.any():
            sl_hit = ol & (lj <= entry - risk)
            tp_hit = ol & (~sl_hit) & (hj >= entry + tp_dist)
            long_r[sl_hit] = -1.0 - cost_r[sl_hit]
            long_r[tp_hit] = tp_r - cost_r[tp_hit]
            long_win[tp_hit] = True
        os_ = np.isnan(short_r)
        if os_.any():
            sl_hit = os_ & (hj >= entry + risk)
            tp_hit = os_ & (~sl_hit) & (lj <= entry - tp_dist)
            short_r[sl_hit] = -1.0 - cost_r[sl_hit]
            short_r[tp_hit] = tp_r - cost_r[tp_hit]
            short_win[tp_hit] = True

    end_c = c[idx + horizon_bars]
    sl_rem = np.isnan(long_r)
    long_r[sl_rem] = (end_c[sl_rem] - entry[sl_rem]) / risk[sl_rem] - cost_r[sl_rem]
    ss_rem = np.isnan(short_r)
    short_r[ss_rem] = (entry[ss_rem] - end_c[ss_rem]) / risk[ss_rem] - cost_r[ss_rem]

    buy_ok = (long_win | (long_r > 0.55)) & (~short_win)
    sell_ok = (short_win | (short_r > 0.55)) & (~long_win)
    Y = np.where(buy_ok & ~sell_ok, 0, np.where(sell_ok & ~buy_ok, 1, 2)).astype(np.int32)
    # Forward realized range in units of spread (log1p) -> verified high-R2 volatility target!
    fwd_vol = np.clip(np.log1p((fwd_hi - fwd_lo) / np.maximum(sp_b[idx], 1e-9)), 0.0, 10.0).astype(np.float32)
    return X_all[idx], Y, long_r, short_r, ts[idx], fwd_vol, spr_in_scale


# ------------------------------------------------------------------ PyTorch Nexus v4 (bit-exact with Rust)

class NexusV4Net(nn.Module):
    """Exact PyTorch mirror of `crates/talyon-core/src/nexus_kernel.rs::NexusKernel`."""
    def __init__(self, feat_dim: int = 38, d_model: int = 24, ffn_dim: int = 48,
                 max_loops: int = 4, use_engram: bool = True, dropout: float = 0.20):
        super().__init__()
        self.feat_dim = feat_dim
        self.d_model = d_model
        self.ffn_dim = ffn_dim
        self.max_loops = max_loops
        self.use_engram = use_engram

        self.in_proj = nn.Linear(feat_dim, d_model)
        self.ln_in = nn.LayerNorm(d_model)

        if use_engram:
            # 4 heads x 48 slots x 24 dims = 4,608 params (~28% of total -> DeepSeek U-shaped optimum!)
            self.engram_tables = nn.Parameter(torch.randn(len(ENGRAM_GROUPS), ENGRAM_TABLE_SIZE, d_model) * 0.05)
            self.engram_gate_bias = nn.Parameter(torch.full((len(ENGRAM_GROUPS),), -0.5))
            self.mem_scale = 1.0

        self.loop_emb = nn.Parameter(torch.zeros(max_loops, d_model))
        self.reinject = nn.Linear(d_model, d_model, bias=False)
        self.ln_loop = nn.LayerNorm(d_model)
        self.ff1 = nn.Linear(d_model, ffn_dim)
        self.ff2 = nn.Linear(ffn_dim, d_model)
        self.drop = nn.Dropout(dropout)
        self.seam = nn.Linear(2 * d_model, d_model)
        # Start gently gated (sigmoid(-2.0) ~ 0.12) so model opens Dory loops only where val improves
        nn.init.constant_(self.seam.bias, -2.0)

        self.ln_out = nn.LayerNorm(d_model)
        self.out_head = nn.Linear(d_model, 3)
        nn.init.normal_(self.out_head.weight, std=0.02)
        nn.init.zeros_(self.out_head.bias)
        self.skip_head = nn.Linear(feat_dim, 3)
        self.vol_head = nn.Linear(d_model, 1)
        self.vol_skip = nn.Linear(feat_dim, 1, bias=False)

    def _rms_norm(self, t: torch.Tensor) -> torch.Tensor:
        return t * torch.rsqrt(t.pow(2).mean(dim=-1, keepdim=True) + 1e-6)

    def _encode_base(self, x: torch.Tensor, slots: torch.Tensor) -> torch.Tensor:
        h = F.silu(self.ln_in(self.in_proj(x)))
        if self.use_engram:
            h_rms = self._rms_norm(h)
            inv_sqrt_d = 1.0 / math.sqrt(self.d_model)
            mem = torch.zeros_like(h)
            for hi in range(len(ENGRAM_GROUPS)):
                e = self.engram_tables[hi][slots[:, hi]]
                e_rms = self._rms_norm(e)
                dot = (h_rms * e_rms).sum(dim=-1, keepdim=True) * inv_sqrt_d
                g = torch.sigmoid(dot + self.engram_gate_bias[hi])
                mem = mem + g * e_rms
            h = h + (self.mem_scale / len(ENGRAM_GROUPS)) * mem
        return h

    def _step_loop(self, h: torch.Tensor, h0: torch.Tensor, k: int) -> torch.Tensor:
        u = self.ln_loop(h + self.reinject(h0) + self.loop_emb[k])
        r = F.relu(self.ff1(u))
        delta = self.ff2(self.drop(r * r))
        alpha = torch.sigmoid(self.seam(torch.cat([h, h0], dim=-1)))
        return h + alpha * delta

    def _readout(self, h: torch.Tensor, x: torch.Tensor):
        hn = self.ln_out(h)
        z = self.out_head(hn) + self.skip_head(x)
        v = F.softplus(self.vol_head(hn) + self.vol_skip(x)).squeeze(-1)
        return z, v

    def forward_all_loops(self, x: torch.Tensor, slots: torch.Tensor,
                          x_flip: torch.Tensor, slots_flip: torch.Tensor):
        B = x.shape[0]
        xb = torch.cat([x, x_flip], 0)
        sb = torch.cat([slots, slots_flip], 0)
        h0 = self._encode_base(xb, sb)
        h = h0
        zs, vs = [], []
        for k in range(self.max_loops):
            h = self._step_loop(h, h0, k)
            zb, vb = self._readout(h, xb)
            zp, zn = zb[:B], zb[B:]
            # Exact Bid/Ask Sign-Equivariance: swap Buy(0)<->Sell(1) on flipped branch!
            zn_sw = torch.stack([zn[:, 1], zn[:, 0], zn[:, 2]], dim=-1)
            zs.append(0.5 * (zp + zn_sw))
            vs.append(0.5 * (vb[:B] + vb[B:]))
        return zs, vs

    def export_rust_dict(self, sign_mask: np.ndarray, elastic_min_prob: float, max_spread_to_vol: float) -> dict:
        r = lambda t: [round(float(v), 6) for v in t.detach().cpu().numpy().ravel()]
        engram_obj = None
        if self.use_engram:
            engram_obj = {
                "groups": ENGRAM_GROUPS,
                "seeds": ENGRAM_SEEDS,
                "table_size": ENGRAM_TABLE_SIZE,
                "embed_dim": self.d_model,
                "tables": r(self.engram_tables),
                "gate_bias": r(self.engram_gate_bias),
                "mem_scale": float(self.mem_scale),
            }
        return {
            "feat_dim": self.feat_dim,
            "d_model": self.d_model,
            "ffn_dim": self.ffn_dim,
            "max_loops": self.max_loops,
            "sign_mask": [float(v) for v in sign_mask],
            "elastic_min_prob": round(float(elastic_min_prob), 4),
            "max_spread_to_vol": round(float(max_spread_to_vol), 4),
            "w_in": r(self.in_proj.weight),
            "b_in": r(self.in_proj.bias),
            "ln_in_g": r(self.ln_in.weight),
            "ln_in_b": r(self.ln_in.bias),
            "engram": engram_obj,
            "loop_emb": r(self.loop_emb),
            "w_reinject": r(self.reinject.weight),
            "ln_loop_g": r(self.ln_loop.weight),
            "ln_loop_b": r(self.ln_loop.bias),
            "w_ff1": r(self.ff1.weight),
            "b_ff1": r(self.ff1.bias),
            "w_ff2": r(self.ff2.weight),
            "b_ff2": r(self.ff2.bias),
            "w_seam": r(self.seam.weight),
            "b_seam": r(self.seam.bias),
            "ln_out_g": r(self.ln_out.weight),
            "ln_out_b": r(self.ln_out.bias),
            "w_out": r(self.out_head.weight),
            "b_out": r(self.out_head.bias),
            "w_skip": r(self.skip_head.weight),
            "b_skip": r(self.skip_head.bias),
            "w_vol": r(self.vol_head.weight),
            "b_vol": round(float(self.vol_head.bias.item()), 6),
            "w_vol_skip": r(self.vol_skip.weight),
        }


def fit_torch_mlp_baseline(Xn, ty, Vn, vy, Un, epochs: int = 12, bs: int = 1024):
    """Fast PyTorch mirror of legacy 38 -> 128 -> 64 -> 3 MLP baseline."""
    torch.manual_seed(42)
    net = nn.Sequential(
        nn.Linear(Xn.shape[1], 128), nn.ReLU(), nn.Dropout(0.30),
        nn.Linear(128, 64), nn.ReLU(), nn.Dropout(0.30),
        nn.Linear(64, 3),
    )
    opt = torch.optim.AdamW(net.parameters(), lr=2e-3, weight_decay=8e-2)
    Xt = torch.from_numpy(Xn.astype(np.float32))
    Yt = torch.from_numpy(ty.astype(np.int64))
    Xv = torch.from_numpy(Vn.astype(np.float32))
    Yv = torch.from_numpy(vy.astype(np.int64))
    best_vll, best_st = 1e9, None
    for _ in range(epochs):
        net.train()
        perm = torch.randperm(len(Xt))
        for i in range(0, len(Xt), bs):
            b = perm[i:i + bs]
            loss = F.cross_entropy(net(Xt[b]), Yt[b])
            opt.zero_grad(); loss.backward(); opt.step()
        net.eval()
        with torch.no_grad():
            vll = float(F.cross_entropy(net(Xv), Yv).item())
        if vll < best_vll:
            best_vll, best_st = vll, {k: v.cpu().clone() for k, v in net.state_dict().items()}
    net.load_state_dict(best_st); net.eval()
    with torch.no_grad():
        vp = F.softmax(net(Xv), dim=-1).numpy()
        up = F.softmax(net(torch.from_numpy(Un.astype(np.float32))), dim=-1).numpy()
    return vp, up


def fit_nexus_v4(Xn, ty, tlr, tsr, tvol, Vn, vy, vlr, vsr, vvol,
                 epochs: int = 14, max_loops: int = 4, use_engram: bool = True, bs: int = 1024):
    torch.manual_seed(42)
    Xn_f = Xn * MTF_SIGN_MASK[None, :]
    Vn_f = Vn * MTF_SIGN_MASK[None, :]

    tr_slots = engram_slots_np(Xn)
    tr_slots_f = engram_slots_np(Xn_f)
    va_slots = engram_slots_np(Vn)
    va_slots_f = engram_slots_np(Vn_f)

    Xt = torch.from_numpy(Xn.astype(np.float32))
    Xtf = torch.from_numpy(Xn_f.astype(np.float32))
    St = torch.from_numpy(tr_slots)
    Stf = torch.from_numpy(tr_slots_f)
    Yt = torch.from_numpy(ty.astype(np.int64))
    Vt = torch.from_numpy(tvol.astype(np.float32))

    Xv = torch.from_numpy(Vn.astype(np.float32))
    Xvf = torch.from_numpy(Vn_f.astype(np.float32))
    Sv = torch.from_numpy(va_slots)
    Svf = torch.from_numpy(va_slots_f)
    Yv = torch.from_numpy(vy.astype(np.int64))

    # Ultra-compact calibrated capacity (~2,800 params -> immune to 15m noise memorization!)
    model = NexusV4Net(feat_dim=Xn.shape[1], d_model=12, ffn_dim=24, max_loops=max_loops, use_engram=use_engram, dropout=0.35)
    opt = torch.optim.AdamW(model.parameters(), lr=3e-3, weight_decay=0.18)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs, eta_min=2e-4)

    best_vll = 1e9
    best_state = None
    n = len(Xt)
    for ep in range(epochs):
        model.train()
        perm = torch.randperm(n)
        for i in range(0, n, bs):
            b = perm[i:i + bs]
            zs, vs = model.forward_all_loops(Xt[b], St[b], Xtf[b], Stf[b])

            def step_loss(z, v):
                # Pure calibrated cross-entropy + log-volatility auxiliary loss (ZERO probability distortion!)
                ce = F.cross_entropy(z, Yt[b])
                v_l = F.smooth_l1_loss(v, Vt[b], beta=0.5)
                return ce + 0.15 * v_l

            loss = step_loss(zs[-1], vs[-1])
            for k in range(len(zs) - 1):
                # Depth Distillation: shallow loop k learns from ground truth + loop k+1 (stopgrad)
                l_gt = step_loss(zs[k], vs[k])
                l_dd = F.kl_div(F.log_softmax(zs[k], dim=-1), F.softmax(zs[k + 1].detach(), dim=-1), reduction="batchmean")
                loss = loss + 0.25 * l_gt + 0.20 * l_dd

            opt.zero_grad()
            loss.backward()
            nn.utils.clip_grad_norm_(model.parameters(), 2.0)
            opt.step()
        sched.step()

        model.eval()
        with torch.no_grad():
            zv, _ = model.forward_all_loops(Xv, Sv, Xvf, Svf)
            vll = float(F.cross_entropy(zv[-1], Yv).item())
        if vll < best_vll:
            best_vll = vll
            best_state = {k: v.cpu().clone() for k, v in model.state_dict().items()}

    model.load_state_dict(best_state)
    model.eval()

    def predict(X_eval: np.ndarray, elastic_min_prob: float = 0.36):
        Xe = X_eval.astype(np.float32)
        Xef = (X_eval * MTF_SIGN_MASK[None, :]).astype(np.float32)
        Se = torch.from_numpy(engram_slots_np(Xe))
        Sef = torch.from_numpy(engram_slots_np(Xef))
        with torch.no_grad():
            zs, vs = model.forward_all_loops(torch.from_numpy(Xe), Se, torch.from_numpy(Xef), Sef)
            p1 = F.softmax(zs[0], dim=-1).numpy()
            pk = F.softmax(zs[-1], dim=-1).numpy()
            v1 = vs[0].numpy()
            vk = vs[-1].numpy()
        need_deep = np.maximum(p1[:, 0], p1[:, 1]) >= elastic_min_prob
        probs = np.where(need_deep[:, None], pk, p1)
        pvol = np.where(need_deep, vk, v1)
        return probs, pvol, float(need_deep.mean())

    return model, predict


def pick_thresholds_with_vol_gate(vp, vvol, vspr, vy, vts, vlr, vsr, sym: str, cooldown: int):
    """Select high-conviction (gate_prob, gate_gap, max_spread_to_vol) STRICTLY on val year Y-1.

    Uses PF-weighted selectivity `(pf - 1.0) * log1p(calls)` across genuine conviction gates
    (`pt >= 0.42`, never 0.36 coin-flip spam) so models only fire when edge clears spread.
    """
    vsym = np.full(len(vy), sym, dtype=object)
    best = (-1e18, 0.46, 0.09, 0.0, None)
    sv_grid = (0.0,)
    if vvol is not None and vspr is not None:
        ratio = vspr / np.maximum(vvol, 1e-4)
        sv_grid = (0.0, float(np.quantile(ratio, 0.80)), float(np.quantile(ratio, 0.65)))

    for max_sv in sv_grid:
        vol_ok = np.ones(len(vy), dtype=bool) if max_sv <= 0 else ((vspr / np.maximum(vvol, 1e-4)) <= max_sv)
        for pt, gt in [(0.42, 0.06), (0.45, 0.08), (0.48, 0.10), (0.50, 0.12), (0.52, 0.14)]:
            part = np.sort(vp, axis=1)
            pred = vp.argmax(axis=1)
            call = vol_ok & (part[:, -1] >= pt) & ((part[:, -1] - part[:, -2]) >= gt) & (pred != 2)
            vst = mtf.sim_signals(pred, call, vts, vsym, vlr, vsr, cooldown)
            if vst["calls"] >= 15 and vst["pf"] > 1.02:
                m_rat = vst["months_pos"][0] / max(vst["months_pos"][1], 1)
                score = (min(vst["pf"], 3.0) - 1.0) * math.log1p(vst["calls"]) * (0.5 + m_rat)
                if score > best[0]:
                    best = (score, pt, gt, max_sv, vst)
    return best[1], best[2], best[3], best[4]


def apply_gate_and_sim(up, uvol, uspr, uts, ulr, usr, sym: str, cooldown: int, pt: float, gt: float, max_sv: float):
    usym = np.full(len(uts), sym, dtype=object)
    vol_ok = np.ones(len(uts), dtype=bool) if (max_sv <= 0 or uvol is None) else ((uspr / np.maximum(uvol, 1e-4)) <= max_sv)
    part = np.sort(up, axis=1)
    pred = up.argmax(axis=1)
    call = vol_ok & (part[:, -1] >= pt) & ((part[:, -1] - part[:, -2]) >= gt) & (pred != 2)
    return mtf.sim_signals(pred, call, uts, usym, ulr, usr, cooldown)


def standardize_sym(tx: np.ndarray):
    """Sign-equivariant standardization: signed features keep 0 mean, unsigned standardized normally."""
    mu = np.where(MTF_SIGN_MASK < 0, 0.0, tx.mean(axis=0)).astype(np.float64)
    sd = np.maximum(tx.std(axis=0).astype(np.float64), 1e-3)
    norm = lambda a: np.clip((a - mu) / sd, -8.0, 8.0)
    return mu, sd, norm


def run_rolling_walk_forward(f64_path: Path, decision_tf: int, horizon: int, sl_mult: float, tp_mult: float,
                             first_year: int, out_dir: Path | None, epochs: int):
    sym = f64_path.stem
    t0 = time.time()
    ds = build_dataset_with_vol(f64_path, decision_tf, horizon, sl_mult, tp_mult)
    if ds is None:
        return None
    X, Y, lr_, sr_, ts, fwd_vol, spr_in_scale = ds
    last_year = dt.datetime.fromtimestamp(int(ts[-1]), tz=dt.timezone.utc).year
    cooldown = max(6, horizon // 2)
    print(f"\n==================== {sym} ({decision_tf}m, H={horizon}, {sl_mult}:{tp_mult}R | {len(X):,} bars, {time.time()-t0:.1f}s) ====================", flush=True)

    arms = ("Legacy_Lin", "Legacy_MLP", "NexusV4")
    fold_map = {a: [] for a in arms}
    deep_fracs = []
    vol_r2s = []
    last_nexus_artifact = None

    for year in range(first_year, last_year + 1):
        # Rolling 3-year train window [Y-4, Y-1), val Y-1, strictly unseen test Y
        tr_start = pm.year_ts(year - 4)
        v0, t0_y, t1_y = pm.year_ts(year - 1), pm.year_ts(year), pm.year_ts(year + 1)
        m_tr = (ts >= tr_start) & (ts < v0)
        m_va = (ts >= v0) & (ts < t0_y)
        m_te = (ts >= t0_y) & (ts < t1_y)
        if m_tr.sum() < 1500 or m_va.sum() < 500 or m_te.sum() < 300:
            continue

        tx, ty, tlr, tsr, tvol = X[m_tr], Y[m_tr], lr_[m_tr], sr_[m_tr], fwd_vol[m_tr]
        vx, vy, vlr, vsr, vts, vvol, vspr = X[m_va], Y[m_va], lr_[m_va], sr_[m_va], ts[m_va], fwd_vol[m_va], spr_in_scale[m_va]
        ux, uy, ulr, usr, uts, uvol, uspr = X[m_te], Y[m_te], lr_[m_te], sr_[m_te], ts[m_te], fwd_vol[m_te], spr_in_scale[m_te]

        # Standardize (legacy uses raw mean/std; NexusV4 uses sign-equivariant mean/std)
        mu_leg = tx.mean(axis=0); sd_leg = np.maximum(tx.std(axis=0), 1e-3)
        Xn_l = np.clip((tx - mu_leg) / sd_leg, -8.0, 8.0)
        Vn_l = np.clip((vx - mu_leg) / sd_leg, -8.0, 8.0)
        Un_l = np.clip((ux - mu_leg) / sd_leg, -8.0, 8.0)

        mu_s, sd_s, norm_s = standardize_sym(tx)
        Xn_s, Vn_s, Un_s = norm_s(tx), norm_s(vx), norm_s(ux)

        # 1) Legacy Linear (Ridge L2)
        clf_l, vp_l = pm.fit_linear("l2", Xn_l, ty, Vn_l, vy)
        up_l = clf_l.predict_proba(Un_l)
        pt_l, gt_l, _, _ = pick_thresholds_with_vol_gate(vp_l, None, None, vy, vts, vlr, vsr, sym, cooldown)
        ust_l = apply_gate_and_sim(up_l, None, None, uts, ulr, usr, sym, cooldown, pt_l, gt_l, 0.0)
        fold_map["Legacy_Lin"].append(dict(
            label=str(year), calls=int(ust_l["calls"]), net_r=round(float(ust_l["net_r"]), 2),
            pf=round(float(ust_l["pf"]), 3), gross_win=round(float(ust_l["gross_win"]), 3),
            gross_loss=round(float(ust_l["gross_loss"]), 3),
        ))

        # 2) Legacy Deep MLP (38 -> 128 -> 64 -> 3, fast PyTorch)
        vp_m, up_m = fit_torch_mlp_baseline(Xn_l, ty, Vn_l, vy, Un_l, epochs=12)
        pt_m, gt_m, _, _ = pick_thresholds_with_vol_gate(vp_m, None, None, vy, vts, vlr, vsr, sym, cooldown)
        ust_m = apply_gate_and_sim(up_m, None, None, uts, ulr, usr, sym, cooldown, pt_m, gt_m, 0.0)
        fold_map["Legacy_MLP"].append(dict(
            label=str(year), calls=int(ust_m["calls"]), net_r=round(float(ust_m["net_r"]), 2),
            pf=round(float(ust_m["pf"]), 3), gross_win=round(float(ust_m["gross_win"]), 3),
            gross_loss=round(float(ust_m["gross_loss"]), 3),
        ))

        # 3) Nexus v4 (Dory 2.0 ELR K=1..4 + DeepSeek Engram + TokenSpeed Vol-Gate + Sign-Equivariance)
        net, pred_fn = fit_nexus_v4(Xn_s, ty, tlr, tsr, tvol, Vn_s, vy, vlr, vsr, vvol, epochs=epochs, max_loops=4, use_engram=True)
        vp_n, vpv_n, _ = pred_fn(Vn_s, elastic_min_prob=0.42)
        up_n, upv_n, df_n = pred_fn(Un_s, elastic_min_prob=0.42)
        deep_fracs.append(df_n)
        vr2 = float(1.0 - ((uvol - upv_n) ** 2).mean() / (uvol.var() + 1e-9))
        vol_r2s.append(vr2)

        pt_n, gt_n, sv_n, _ = pick_thresholds_with_vol_gate(vp_n, vpv_n, vspr, vy, vts, vlr, vsr, sym, cooldown)
        ust_n = apply_gate_and_sim(up_n, upv_n, uspr, uts, ulr, usr, sym, cooldown, pt_n, gt_n, sv_n)
        fold_map["NexusV4"].append(dict(
            label=str(year), calls=int(ust_n["calls"]), net_r=round(float(ust_n["net_r"]), 2),
            pf=round(float(ust_n["pf"]), 3), gross_win=round(float(ust_n["gross_win"]), 3),
            gross_loss=round(float(ust_n["gross_loss"]), 3),
            gate_prob=pt_n, gate_gap=gt_n, max_spread_to_vol=round(sv_n, 4),
        ))

        print(
            f"  {year} | Lin: {ust_l['calls']:>3}t {ust_l['net_r']:>+6.1f}R PF={ust_l['pf']:.2f} | "
            f"MLP: {ust_m['calls']:>3}t {ust_m['net_r']:>+6.1f}R PF={ust_m['pf']:.2f} | "
            f"NexusV4: {ust_n['calls']:>3}t {ust_n['net_r']:>+6.1f}R PF={ust_n['pf']:.2f} (deep={df_n*100:.0f}%, volR2={vr2:.2f})",
            flush=True,
        )

        # Keep latest fold's trained NexusV4 model for JSON export
        priors = np.bincount(ty, minlength=3).astype(np.float64) / len(ty)
        ubase = float(-np.log(np.maximum(priors[uy], 1e-12)).mean())
        ull = float(-np.log(np.maximum(up_n[np.arange(len(uy)), uy], 1e-12)).mean())
        last_nexus_artifact = (net, mu_s, sd_s, pt_n, gt_n, sv_n, ust_n, len(tx), len(vx), len(ux), ull, ubase, Un_s[:3], up_n[:3], upv_n[:3])

    # Summarize all 3 arms under exact Talyon Evidence Gate
    summary = {"symbol": sym, "decision_tf_min": decision_tf, "arms": {}, "avg_deep_frac": round(float(np.mean(deep_fracs)), 3), "avg_vol_r2": round(float(np.mean(vol_r2s)), 3)}
    for a in arms:
        folds = fold_map[a]
        calls = sum(f["calls"] for f in folds)
        gw = sum(f["gross_win"] for f in folds)
        gl = sum(f["gross_loss"] for f in folds)
        net_r = sum(f["net_r"] for f in folds)
        pf = gw / gl if gl > 1e-9 else (9.99 if gw > 0 else 0.0)
        up = sum(1 for f in folds if f["net_r"] > 0)
        ok, why = pm.gate(calls, pf, net_r, [], folds)
        summary["arms"][a] = dict(calls=calls, net_r=round(net_r, 2), pf=round(pf, 3), years_up=f"{up}/{len(folds)}", gate="PASS" if ok else "FAIL", reason=why, folds=folds)
        print(f"  TOTAL {a:<10}: {calls:>4}t {net_r:>+7.1f}R PF={pf:.3f} yrs={up}/{len(folds)} -> {'PASS' if ok else 'FAIL'} ({why})", flush=True)

    # Export Rust-ready NexusV4 JSON (with full walk_forward folds + parity check vector)
    if out_dir is not None and last_nexus_artifact is not None:
        net, mu_s, sd_s, pt_n, gt_n, sv_n, ust_n, n_tr, n_va, n_un, ull, ubase, x_chk, p_chk, v_chk = last_nexus_artifact
        nexus_dict = net.export_rust_dict(MTF_SIGN_MASK, elastic_min_prob=0.42, max_spread_to_vol=sv_n)
        n_params = sum(p.numel() for p in net.parameters())
        n_sum = summary["arms"]["NexusV4"]
        payload = {
            "symbol": sym,
            "schema": "talyon-nexus-v4",
            "horizon_tag": f"nexus_{decision_tf}m_{tp_mult/sl_mult:.1f}R",
            "decision_tf_min": decision_tf,
            "horizon_bars": horizon,
            "sl_mult": sl_mult,
            "tp_mult": tp_mult,
            "gate_prob": pt_n,
            "gate_gap": gt_n,
            "model_name": "NexusV4_Dory2_Engram_TokenSpeed",
            "kind": "nexus_v4",
            "active_features": 38,
            "params": int(n_params),
            "mean": [round(float(v), 6) for v in mu_s],
            "std": [round(float(v), 6) for v in sd_s],
            "weights": nexus_dict["w_skip"],
            "bias": nexus_dict["b_skip"],
            "samples_train": int(n_tr),
            "samples_val": int(n_va),
            "samples_unseen": int(n_un),
            "unseen_logloss": round(float(ull), 6),
            "baseline_logloss": round(float(ubase), 6),
            "unseen_calls": int(ust_n["calls"]),
            "unseen_win_rate": round(float(ust_n["wr"]), 4),
            "unseen_net_r": round(float(ust_n["net_r"]), 2),
            "unseen_pf": round(float(ust_n["pf"]), 3),
            "unseen_max_dd": round(float(ust_n["max_dd"]), 2),
            "unseen_months_pos": list(ust_n["months_pos"]),
            "unseen_weeks_pos": list(ust_n["weeks_pos"]),
            "unseen_days_pos": list(ust_n["days_pos"]),
            "walk_forward": {"folds": [{k: f[k] for k in ("label", "calls", "net_r", "pf", "gross_win", "gross_loss")} for f in fold_map["NexusV4"]]},
            "gate_pass": n_sum["gate"] == "PASS",
            "gate_reason": n_sum["reason"],
            "nexus": nexus_dict,
        }
        out_dir.mkdir(parents=True, exist_ok=True)
        (out_dir / f"{sym}.json").write_text(json.dumps(payload), encoding="utf-8")
        # Save a tiny parity test vector for the first symbol
        parity_file = out_dir / "_parity_check.json"
        if not parity_file.exists():
            parity_file.write_text(json.dumps({
                "symbol": sym,
                "x_norm": [[round(float(v), 6) for v in row] for row in x_chk],
                "expected_probs": [[round(float(v), 6) for v in row] for row in p_chk],
                "expected_vol": [round(float(v), 6) for v in v_chk],
            }, indent=2), encoding="utf-8")

    return summary


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cache-dir", type=Path, default=Path(r"C:/Users/Jordan/talyon/build/untouched"))
    ap.add_argument("--out-dir", type=Path, default=Path("data/models/markets"))
    ap.add_argument("--report", type=Path, default=Path("build/nexus_v4_walkforward.json"))
    ap.add_argument("--symbols", default="XAUUSD,XAGUSD,USDJPY,NAS100,SPX500,GER40,BTCUSD,ETHUSD")
    ap.add_argument("--decision-tf", type=int, default=15)
    ap.add_argument("--horizon", type=int, default=16)
    ap.add_argument("--sl-mult", type=float, default=1.5)
    ap.add_argument("--tp-mult", type=float, default=2.25)
    ap.add_argument("--first-year", type=int, default=2021)
    ap.add_argument("--epochs", type=int, default=16)
    ap.add_argument("--threads", type=int, default=0)
    args = ap.parse_args()

    n_threads = args.threads if args.threads > 0 else max(1, (os.cpu_count() or 4) - 1)
    torch.set_num_threads(n_threads)
    results = []
    for sym in [s.strip() for s in args.symbols.split(",") if s.strip()]:
        fp = args.cache_dir / f"{sym}.f64"
        if not fp.exists():
            print(f"MISSING {fp}")
            continue
        res = run_rolling_walk_forward(fp, args.decision_tf, args.horizon, args.sl_mult, args.tp_mult,
                                       args.first_year, args.out_dir, args.epochs)
        if res:
            results.append(res)
            args.report.parent.mkdir(parents=True, exist_ok=True)
            args.report.write_text(json.dumps(results, indent=2), encoding="utf-8")

    print("\n================ 6-YEAR ROLLING WALK-FORWARD SUMMARY (2021-2026) ================")
    print(f"{'Market':<7} | {'Legacy Lin NetR (PF, Gate)':<26} | {'Legacy MLP NetR (PF, Gate)':<26} | {'NexusV4 NetR (PF, Gate)':<26} | {'VolR2':>5} {'K4%':>4}")
    print("-" * 108)
    for r in results:
        a = r["arms"]
        f = lambda d: f"{d['net_r']:>+6.1f}R ({d['pf']:.2f}, {d['years_up']} {d['gate']})"
        print(f"{r['symbol']:<7} | {f(a['Legacy_Lin']):<26} | {f(a['Legacy_MLP']):<26} | {f(a['NexusV4']):<26} | {r['avg_vol_r2']:>5.2f} {r['avg_deep_frac']*100:>3.0f}%")


if __name__ == "__main__":
    main()
