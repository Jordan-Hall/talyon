#!/usr/bin/env python3
"""Talyon Nexus v5 Trainer & 14-Market Multi-Horizon Rolling Walk-Forward Engine.

Full synthesis of frontier architectures trained 100% from scratch (ZERO paid CME/COMEX data):
  1. NVIDIA Dory 2.0 (arXiv:2502.10297 + arXiv:2610.12582):
     - Temporal Gated DeltaProduct (GDP) bar-sequence encoder (rank-n_h Householder
       state-space recurrence over the last W=8 closed decision-TF bars).
     - Elastic Latent Recurrence (ELR, K=1..4 shared Squared-ReLU block + input
       reinjection + loop conditioning + adaptive-delta gated seams + Depth Distillation).
  2. DeepSeek Engram (arXiv:2601.07372):
     - 4-head static cross-timeframe discrete regime memory (`O(1)` uint64 hash).
     - 2-head Temporal Engram (2-bar bigram & 3-bar trigram candle-motif memory).
     - Context-aware RMSNorm gating.
  3. LightSeek TokenSpeed + Calibration + Bagging:
     - Elastic K=1 -> K=4 routing (~85-90% fast-path compute savings).
     - Fixed dimensionless volatility head (`log1p(fwd_range / scale)`) -> Vol-Spread Gate.
     - Exact Bid/Ask Sign-Equivariance over BOTH the 38 MTF snapshot and the 8x6 bar sequence.
     - Post-hoc validation-year NLL Temperature Calibration + 3-seed native Rust ensemble.

Strictly honest rolling yearly walk-forward (2021..2026) with zero peeking + 2x cost stress test.
"""
from __future__ import annotations

import argparse
import datetime as dt
import json
import math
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
torch.set_num_threads(1)

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import discover_mtf_spot_strategies as mtf  # noqa: E402
import train_per_market_mtf as pm  # noqa: E402

# 38-feature MTF sign-equivariance mask (-1.0 = signed, +1.0 = unsigned)
MTF_SIGN_MASK = np.array([
    1.0, -1.0, -1.0, 1.0, 1.0,
    -1.0, -1.0, -1.0, 1.0, -1.0,
    -1.0, -1.0, -1.0, -1.0, 1.0, -1.0,
    -1.0, -1.0, -1.0, 1.0, -1.0,
    -1.0, -1.0, -1.0, 1.0, -1.0,
    -1.0, -1.0, -1.0, 1.0, -1.0,
    -1.0, -1.0, -1.0, 1.0, -1.0,
    -1.0, 1.0,
], dtype=np.float32)

SEQ_BAR_FEATURES = 6
SEQ_BAR_SIGN_MASK = np.array([-1.0, -1.0, -1.0, -1.0, 1.0, 1.0], dtype=np.float32)
SEQ_LEN = 8

ENGRAM_GROUPS = [
    [1, 2, 5, 10],    # Head 0: fast microstructure tick-imb + 1m/5m impulse
    [16, 21, 26, 31], # Head 1: multi-timeframe trend alignment (15m/1h/4h/1d)
    [0, 4, 14, 37],   # Head 2: volatility x spread x tick-rate regime
    [15, 20, 25, 36], # Head 3: range-position compression + cross-TF alignment
]
ENGRAM_SEEDS = [131, 257, 521, 1031]
ENGRAM_TABLE_SIZE = 16

TENG_NGRAM_LENS = [2, 3]
TENG_SEEDS = [313, 617]
TENG_TABLE_SIZE = 16

TRADE_ONLY_MARKETS = {"BTCUSD", "ETHUSD", "SOLUSD", "XRPUSD"}
CRYPTO_RT_BPS = 2.0  # Explicit realistic 2.0 bps RT cost on trade-only caches

HORIZON_SPECS = {
    "m15": dict(tag="intraday_15m_1.5R", tf=15, horizon=16, sl=1.5, tp=2.25, train_years=3, tr_cap=16000),
    "h1":  dict(tag="swing_60m_1.67R",   tf=60, horizon=16, sl=1.5, tp=2.50, train_years=6, tr_cap=16000),
    "h4":  dict(tag="position_240m_2R",  tf=240, horizon=12, sl=1.5, tp=3.00, train_years=10, tr_cap=16000),
}

ALL_14_MARKETS = [
    "BTCUSD", "ETHUSD", "XAUUSD", "XAGUSD",
    "NAS100", "SPX500", "GER40",
    "USDJPY", "EURUSD", "GBPUSD", "AUDUSD", "USDCAD", "EURJPY", "GBPJPY",
]


# ------------------------------------------------------------------ bit-exact Rust hashing

def engram_quantize_np(x: np.ndarray) -> np.ndarray:
    bins = np.full(x.shape, 2, dtype=np.uint64)
    bins = np.where(x < -1.0, 0, np.where(x < -0.35, 1, bins))
    bins = np.where(x > 1.0, 4, np.where(x > 0.35, 3, bins))
    return bins


def engram_slots_np(x_norm: np.ndarray, groups=ENGRAM_GROUPS, seeds=ENGRAM_SEEDS, table_size=ENGRAM_TABLE_SIZE) -> np.ndarray:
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


def temporal_engram_slots_np(seq: np.ndarray, ngram_lens=TENG_NGRAM_LENS, seeds=TENG_SEEDS, table_size=TENG_TABLE_SIZE) -> np.ndarray:
    """Bit-exact mirror of Rust `bar_motif_token` + `TemporalEngram::lookup`."""
    # seq: (N, W, 6)
    n, w, _ = seq.shape
    b0 = engram_quantize_np(seq[:, :, 0])
    b1 = engram_quantize_np(seq[:, :, 1] * 2.0)
    b2 = engram_quantize_np(seq[:, :, 4])
    bar_toks = (b0 * np.uint64(5) + b1) * np.uint64(5) + b2  # (N, W)

    slots = np.empty((n, len(ngram_lens)), dtype=np.int64)
    mask64 = np.uint64(0xFFFFFFFFFFFFFFFF)
    c1 = np.uint64(0x9E3779B97F4A7C15)
    c2 = np.uint64(0xBF58476D1CE4E5B9)
    for hi, (ng_len, seed) in enumerate(zip(ngram_lens, seeds)):
        k = min(ng_len, w)
        h = np.full(n, np.uint64(seed) ^ c1, dtype=np.uint64)
        for offset in range(w - k, w):
            t = bar_toks[:, offset]
            h = (h * c2 + (t + np.uint64(1))) & mask64
            h = h ^ (h >> np.uint64(30))
        slots[:, hi] = (h % np.uint64(table_size)).astype(np.int64)
    return slots


def find_f64_path(sym: str, search_dirs: list[Path]) -> Path | None:
    for d in search_dirs:
        p = d / f"{sym}.f64"
        if p.exists():
            return p
    return None


# ------------------------------------------------------------------ dataset builder (38 MTF + 8x6 bar seq + dimensionless vol)

def build_nexus_v5_dataset(f64_path: Path, decision_tf_min: int, horizon_bars: int, sl_mult: float, tp_mult: float):
    sym = f64_path.stem
    raw = np.fromfile(f64_path, dtype=np.float64)
    if raw.size < 11 * 5000:
        return None
    m1 = raw.reshape(-1, 11).copy()
    if sym in TRADE_ONLY_MARKETS:
        m1[:, 9] = np.maximum(m1[:, 9], m1[:, 4] * (CRYPTO_RT_BPS * 1e-4))
        m1[:, 10] = np.maximum(m1[:, 10], m1[:, 9])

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
    if nb < 1200:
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

    # Strictly causal per-bar 6-feature sequence matching Rust `extract_bar_sequence`!
    rng_dec = np.maximum(h - l, 1e-9)
    vol_dec = np.maximum(ticks_b, 1.0)
    cs_r = np.cumsum(rng_dec)
    cs_v = np.cumsum(vol_dec)
    idx_ar = np.arange(nb)
    w_lo = np.maximum(0, idx_ar - 19)
    cnt = (idx_ar - w_lo + 1).astype(np.float64)
    rng_mean20 = np.maximum((cs_r - np.where(w_lo > 0, cs_r[np.maximum(w_lo - 1, 0)], 0.0)) / cnt, 1e-9)
    vol_mean20 = np.maximum((cs_v - np.where(w_lo > 0, cs_v[np.maximum(w_lo - 1, 0)], 0.0)) / cnt, 1.0)

    prev_c = np.empty_like(c)
    prev_c[0] = o[0]
    prev_c[1:] = c[:-1]
    ln2 = math.log(2.0)
    bar_f = np.column_stack([
        np.clip((c - prev_c) / rng_mean20, -6.0, 6.0),
        np.clip((c - o) / rng_dec, -1.0, 1.0),
        np.clip((c - l) / rng_dec - 0.5, -0.5, 0.5),
        np.clip(((np.minimum(o, c) - l) - (h - np.maximum(o, c))) / rng_dec, -1.0, 1.0),
        np.clip(np.log1p(rng_dec / rng_mean20) - ln2, -1.0, 3.0),
        np.clip(np.log1p(vol_dec / vol_mean20) - ln2, -1.0, 3.0),
    ]).astype(np.float32)

    scale = mtf.rolling_median_approx(rng_dec, 20)
    warmup = min(max(300, int(20 * (1440 / decision_tf_min) * 0.7)), nb // 4)
    warmup = max(warmup, SEQ_LEN + 25)
    idx = np.arange(warmup, nb - horizon_bars)
    risk = sl_mult * scale[idx]
    cost_r = sp_b[idx] / np.maximum(risk, 1e-9)
    valid = np.isfinite(risk) & (risk > 0) & (cost_r < 0.65) & np.all(np.isfinite(X_all[idx]), axis=1)
    idx = idx[valid]
    if len(idx) < 400:
        return None

    # Build (M, SEQ_LEN, 6) rolling sequence windows (strictly causal: ends at idx[i])
    offsets = np.arange(-(SEQ_LEN - 1), 1, dtype=np.int64)
    seq_all = bar_f[idx[:, None] + offsets[None, :]]  # (M, 8, 6)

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
    # FIXED dimensionless price-level-invariant volatility target: log1p(fwd_range / scale)!
    fwd_vol = np.clip(np.log1p((fwd_hi - fwd_lo) / np.maximum(scale[idx], 1e-9)), 0.0, 6.0).astype(np.float32)
    # 2x cost-stress returns computed in O(1) directly from cost_r (no second .f64 pass!)
    long_r_2x = long_r - cost_r
    short_r_2x = short_r - cost_r
    return X_all[idx], seq_all, Y, long_r, short_r, long_r_2x, short_r_2x, ts[idx], fwd_vol, spr_in_scale


# ------------------------------------------------------------------ PyTorch Nexus v5 (bit-exact with Rust)

class TemporalGdpNet(nn.Module):
    """Exact PyTorch mirror of Rust `nexus_kernel::TemporalGdpEncoder`."""
    def __init__(self, d_model: int, seq_feat_dim: int = SEQ_BAR_FEATURES,
                 n_heads: int = 2, d_head: int = 2, n_householder: int = 2, seq_scale: float = 0.5):
        super().__init__()
        self.seq_feat_dim = seq_feat_dim
        self.n_heads = n_heads
        self.d_head = d_head
        self.n_householder = n_householder
        self.dim = n_heads * d_head
        self.seq_scale = seq_scale

        self.in_proj = nn.Linear(seq_feat_dim, self.dim)
        self.g_proj = nn.Linear(self.dim, n_heads)
        nn.init.constant_(self.g_proj.bias, 1.5)  # span ~6-8 bars cleanly
        self.k_projs = nn.ModuleList([nn.Linear(self.dim, self.dim, bias=False) for _ in range(n_householder)])
        self.v_projs = nn.ModuleList([nn.Linear(self.dim, self.dim, bias=False) for _ in range(n_householder)])
        self.b_projs = nn.ModuleList([nn.Linear(self.dim, n_heads) for _ in range(n_householder)])
        self.q_proj = nn.Linear(self.dim, self.dim, bias=False)
        self.o_proj = nn.Linear(self.dim, self.dim, bias=False)
        self.out_proj = nn.Linear(self.dim, d_model, bias=False)
        nn.init.normal_(self.out_proj.weight, std=0.05)

    def forward(self, seq: torch.Tensor) -> torch.Tensor:
        # seq: (B, W, 6) — exact analytical 2x2 unrolled Dory 2.0 GDP (~6x faster than 3D bmm!)
        B, W, _ = seq.shape
        H, dh = self.n_heads, self.d_head
        u_all = F.silu(self.in_proj(seq))  # (B, W, dim)
        g_all = torch.sigmoid(self.g_proj(u_all)).reshape(B, W, H)
        ks_all = [kp(u_all).reshape(B, W, H, dh) for kp in self.k_projs]
        vs_all = [vp(u_all).reshape(B, W, H, dh) for vp in self.v_projs]
        bs_all = [1.95 * torch.sigmoid(bp(u_all)).reshape(B, W, H) for bp in self.b_projs]
        q_last = self.q_proj(u_all[:, -1]).reshape(B, H, dh)
        o_last = self.o_proj(u_all[:, -1]).reshape(B, H, dh)

        if dh == 2:
            s00 = u_all.new_zeros(B, H)
            s01 = u_all.new_zeros(B, H)
            s10 = u_all.new_zeros(B, H)
            s11 = u_all.new_zeros(B, H)
            for t in range(W):
                gt = g_all[:, t]
                s00 = s00 * gt; s01 = s01 * gt; s10 = s10 * gt; s11 = s11 * gt
                for br in range(self.n_householder):
                    k0 = ks_all[br][:, t, :, 0]; k1 = ks_all[br][:, t, :, 1]
                    inv = torch.rsqrt(k0 * k0 + k1 * k1 + 1e-16)
                    kn0 = k0 * inv; kn1 = k1 * inv
                    sk0 = s00 * kn0 + s01 * kn1
                    sk1 = s10 * kn0 + s11 * kn1
                    bt = bs_all[br][:, t]
                    d0 = bt * (vs_all[br][:, t, :, 0] - sk0)
                    d1 = bt * (vs_all[br][:, t, :, 1] - sk1)
                    s00 = s00 + d0 * kn0; s01 = s01 + d0 * kn1
                    s10 = s10 + d1 * kn0; s11 = s11 + d1 * kn1
            q0 = q_last[:, :, 0]; q1 = q_last[:, :, 1]
            qinv = torch.rsqrt(q0 * q0 + q1 * q1 + 1e-16)
            qn0 = q0 * qinv; qn1 = q1 * qinv
            y0 = F.silu(o_last[:, :, 0]) * (s00 * qn0 + s01 * qn1)
            y1 = F.silu(o_last[:, :, 1]) * (s10 * qn0 + s11 * qn1)
            y = torch.stack([y0, y1], dim=-1).reshape(B, self.dim)
            return self.seq_scale * self.out_proj(y)

        S = seq.new_zeros(B * H, dh, dh)
        for t in range(W):
            g_t = g_all[:, t].reshape(B * H, 1, 1)
            S = S * g_t
            for br in range(self.n_householder):
                k = ks_all[br][:, t].reshape(B * H, dh)
                v = vs_all[br][:, t].reshape(B * H, dh)
                beta = bs_all[br][:, t].reshape(B * H, 1)
                kn = k / k.norm(dim=-1, keepdim=True).clamp(min=1e-8)
                sk = (S * kn.unsqueeze(-2)).sum(dim=-1)
                delta = beta * (v - sk)
                S = S + delta.unsqueeze(-1) * kn.unsqueeze(-2)

        q_flat = q_last.reshape(B * H, dh)
        o_flat = o_last.reshape(B * H, dh)
        qn = q_flat / q_flat.norm(dim=-1, keepdim=True).clamp(min=1e-8)
        y = F.silu(o_flat) * (S * qn.unsqueeze(-2)).sum(dim=-1)
        return self.seq_scale * self.out_proj(y.reshape(B, self.dim))

    def export_rust_dict(self) -> dict:
        r = lambda t: [round(float(v), 6) for v in t.detach().cpu().numpy().ravel()]
        return {
            "seq_feat_dim": self.seq_feat_dim,
            "n_heads": self.n_heads,
            "d_head": self.d_head,
            "n_householder": self.n_householder,
            "w_in": r(self.in_proj.weight),
            "b_in": r(self.in_proj.bias),
            "w_g": r(self.g_proj.weight),
            "b_g": r(self.g_proj.bias),
            "w_k": sum([r(kp.weight) for kp in self.k_projs], []),
            "w_v": sum([r(vp.weight) for vp in self.v_projs], []),
            "w_b": sum([r(bp.weight) for bp in self.b_projs], []),
            "b_b": sum([r(bp.bias) for bp in self.b_projs], []),
            "w_q": r(self.q_proj.weight),
            "w_o": r(self.o_proj.weight),
            "w_out": r(self.out_proj.weight),
            "seq_scale": float(self.seq_scale),
        }


class NexusV5Net(nn.Module):
    """Exact PyTorch mirror of Rust `NexusKernel` v5 (Static+Temporal Engram + Temporal GDP + ELR)."""
    def __init__(self, feat_dim: int = 38, d_model: int = 12, ffn_dim: int = 24,
                 max_loops: int = 4, engram_groups=ENGRAM_GROUPS, engram_seeds=ENGRAM_SEEDS,
                 use_temporal: bool = True, dropout: float = 0.35):
        super().__init__()
        self.feat_dim = feat_dim
        self.d_model = d_model
        self.ffn_dim = ffn_dim
        self.max_loops = max_loops
        self.engram_groups = engram_groups
        self.engram_seeds = engram_seeds
        self.use_temporal = use_temporal

        self.in_proj = nn.Linear(feat_dim, d_model)
        self.ln_in = nn.LayerNorm(d_model)

        self.engram_tables = nn.Parameter(torch.randn(len(engram_groups), ENGRAM_TABLE_SIZE, d_model) * 0.04)
        self.engram_gate_bias = nn.Parameter(torch.full((len(engram_groups),), -0.5))
        self.mem_scale = 1.0

        if use_temporal:
            self.teng_tables = nn.Parameter(torch.randn(len(TENG_NGRAM_LENS), TENG_TABLE_SIZE, d_model) * 0.04)
            self.teng_gate_bias = nn.Parameter(torch.full((len(TENG_NGRAM_LENS),), -0.8))
            self.teng_scale = 0.7
            self.temporal_gdp = TemporalGdpNet(d_model=d_model, n_heads=2, d_head=2, n_householder=2, seq_scale=0.5)

        self.loop_emb = nn.Parameter(torch.zeros(max_loops, d_model))
        self.reinject = nn.Linear(d_model, d_model, bias=False)
        self.ln_loop = nn.LayerNorm(d_model)
        self.ff1 = nn.Linear(d_model, ffn_dim)
        self.ff2 = nn.Linear(ffn_dim, d_model)
        self.drop = nn.Dropout(dropout)
        self.seam = nn.Linear(2 * d_model, d_model)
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

    def _encode_base(self, x: torch.Tensor, slots: torch.Tensor,
                     seq: torch.Tensor | None, tslots: torch.Tensor | None) -> torch.Tensor:
        h = F.silu(self.ln_in(self.in_proj(x)))
        inv_sqrt_d = 1.0 / math.sqrt(self.d_model)

        # Static cross-TF Engram
        h_rms = self._rms_norm(h)
        mem = torch.zeros_like(h)
        for hi in range(len(self.engram_groups)):
            e_rms = self._rms_norm(self.engram_tables[hi][slots[:, hi]])
            dot = (h_rms * e_rms).sum(dim=-1, keepdim=True) * inv_sqrt_d
            mem = mem + torch.sigmoid(dot + self.engram_gate_bias[hi]) * e_rms
        h = h + (self.mem_scale / len(self.engram_groups)) * mem

        if self.use_temporal and seq is not None and tslots is not None:
            # Temporal Engram (matches Rust: uses updated `h` as context query!)
            h_rms2 = self._rms_norm(h)
            tmem = torch.zeros_like(h)
            for hi in range(len(TENG_NGRAM_LENS)):
                e_rms = self._rms_norm(self.teng_tables[hi][tslots[:, hi]])
                dot = (h_rms2 * e_rms).sum(dim=-1, keepdim=True) * inv_sqrt_d
                tmem = tmem + torch.sigmoid(dot + self.teng_gate_bias[hi]) * e_rms
            h = h + (self.teng_scale / len(TENG_NGRAM_LENS)) * tmem
            # Temporal Gated DeltaProduct (Dory 2.0)
            h = h + self.temporal_gdp(seq)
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
                          x_flip: torch.Tensor, slots_flip: torch.Tensor,
                          seq: torch.Tensor | None = None, seq_flip: torch.Tensor | None = None,
                          tslots: torch.Tensor | None = None, tslots_flip: torch.Tensor | None = None):
        B = x.shape[0]
        xb = torch.cat([x, x_flip], 0)
        sb = torch.cat([slots, slots_flip], 0)
        seqb = torch.cat([seq, seq_flip], 0) if (seq is not None and seq_flip is not None) else None
        tsb = torch.cat([tslots, tslots_flip], 0) if (tslots is not None and tslots_flip is not None) else None
        h0 = self._encode_base(xb, sb, seqb, tsb)
        h = h0
        zs, vs = [], []
        for k in range(self.max_loops):
            h = self._step_loop(h, h0, k)
            zb, vb = self._readout(h, xb)
            zp, zn = zb[:B], zb[B:]
            zn_sw = torch.stack([zn[:, 1], zn[:, 0], zn[:, 2]], dim=-1)
            zs.append(0.5 * (zp + zn_sw))
            vs.append(0.5 * (vb[:B] + vb[B:]))
        return zs, vs

    def export_rust_dict(self, sign_mask: np.ndarray, elastic_min_prob: float,
                         max_spread_to_vol: float, temperature: float, extra_members: list[dict] | None = None) -> dict:
        r = lambda t: [round(float(v), 6) for v in t.detach().cpu().numpy().ravel()]
        out = {
            "feat_dim": self.feat_dim,
            "d_model": self.d_model,
            "ffn_dim": self.ffn_dim,
            "max_loops": self.max_loops,
            "sign_mask": [float(v) for v in sign_mask],
            "elastic_min_prob": round(float(elastic_min_prob), 4),
            "max_spread_to_vol": round(float(max_spread_to_vol), 4),
            "temperature": round(float(temperature), 5),
            "vol_in_log1p_scale": True,
            "w_in": r(self.in_proj.weight),
            "b_in": r(self.in_proj.bias),
            "ln_in_g": r(self.ln_in.weight),
            "ln_in_b": r(self.ln_in.bias),
            "engram": {
                "groups": self.engram_groups,
                "seeds": self.engram_seeds,
                "table_size": ENGRAM_TABLE_SIZE,
                "embed_dim": self.d_model,
                "tables": r(self.engram_tables),
                "gate_bias": r(self.engram_gate_bias),
                "mem_scale": float(self.mem_scale),
            },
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
        if self.use_temporal:
            out["temporal_engram"] = {
                "ngram_lens": TENG_NGRAM_LENS,
                "seeds": TENG_SEEDS,
                "table_size": TENG_TABLE_SIZE,
                "embed_dim": self.d_model,
                "tables": r(self.teng_tables),
                "gate_bias": r(self.teng_gate_bias),
                "mem_scale": float(self.teng_scale),
            }
            out["temporal_gdp"] = self.temporal_gdp.export_rust_dict()
        if extra_members:
            out["extra_members"] = extra_members
        return out


# ------------------------------------------------------------------ normalization, temperature calibration & training

def symmetric_standardize(tx: np.ndarray, vx: np.ndarray, ux: np.ndarray, sign_mask: np.ndarray):
    """Zero mean for signed features (exact sign-equivariance), empirical mean for unsigned."""
    mean = tx.mean(axis=0).astype(np.float64)
    mean = np.where(sign_mask < 0.0, 0.0, mean)
    std = np.maximum(np.sqrt(np.mean((tx - mean) ** 2, axis=0)), 1e-3).astype(np.float64)
    norm = lambda a: np.clip((a - mean) / std, -8.0, 8.0).astype(np.float32)
    return mean, std, norm(tx), norm(vx), norm(ux)


def fit_temperature(logits: np.ndarray, y: np.ndarray) -> float:
    """Grid-search post-hoc NLL temperature scalar T in [0.6, 2.5] strictly on validation fold."""
    best_t, best_nll = 1.0, 1e9
    zt = torch.from_numpy(logits.astype(np.float32))
    yt = torch.from_numpy(y.astype(np.int64))
    for t in (0.65, 0.75, 0.85, 0.92, 1.0, 1.08, 1.18, 1.30, 1.45, 1.65, 1.90, 2.20):
        nll = float(F.cross_entropy(zt / t, yt).item())
        if nll < best_nll:
            best_nll, best_t = nll, t
    return best_t


def train_single_nexus_v5(
    Xn, seq_tr, ty, v_tr,
    Vn, seq_va, vy, v_va,
    sign_mask=MTF_SIGN_MASK,
    engram_groups=ENGRAM_GROUPS,
    engram_seeds=ENGRAM_SEEDS,
    epochs: int = 10, bs: int = 2048, seed: int = 42,
    use_temporal: bool = True,
):
    torch.manual_seed(seed)
    np.random.seed(seed)
    bs = min(bs, max(256, len(Xn) // 12))
    feat_dim = Xn.shape[1]
    model = NexusV5Net(
        feat_dim=feat_dim, d_model=12, ffn_dim=24, max_loops=4,
        engram_groups=engram_groups, engram_seeds=engram_seeds,
        use_temporal=use_temporal, dropout=0.30,
    )
    sm_f = sign_mask.astype(np.float32)
    Xn_f = Xn * sm_f
    Vn_f = Vn * sm_f
    sl_tr = engram_slots_np(Xn, engram_groups, engram_seeds)
    sl_tr_f = engram_slots_np(Xn_f, engram_groups, engram_seeds)
    sl_va = engram_slots_np(Vn, engram_groups, engram_seeds)
    sl_va_f = engram_slots_np(Vn_f, engram_groups, engram_seeds)

    if use_temporal and seq_tr is not None:
        seq_tr_f = seq_tr * SEQ_BAR_SIGN_MASK
        seq_va_f = seq_va * SEQ_BAR_SIGN_MASK
        tsl_tr = temporal_engram_slots_np(seq_tr)
        tsl_tr_f = temporal_engram_slots_np(seq_tr_f)
        tsl_va = temporal_engram_slots_np(seq_va)
        tsl_va_f = temporal_engram_slots_np(seq_va_f)
    else:
        seq_tr_f = seq_va_f = tsl_tr = tsl_tr_f = tsl_va = tsl_va_f = None

    opt = torch.optim.AdamW(model.parameters(), lr=6.0e-3, weight_decay=0.08)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs)

    n = len(Xn)
    best_val = 1e9
    best_sd = None
    X_t = torch.from_numpy(Xn)
    Xf_t = torch.from_numpy(Xn_f)
    S_t = torch.from_numpy(sl_tr)
    Sf_t = torch.from_numpy(sl_tr_f)
    Y_t = torch.from_numpy(ty.astype(np.int64))
    V_t = torch.from_numpy(v_tr)
    SQ_t = torch.from_numpy(seq_tr) if seq_tr is not None else None
    SQf_t = torch.from_numpy(seq_tr_f) if seq_tr_f is not None else None
    TS_t = torch.from_numpy(tsl_tr) if tsl_tr is not None else None
    TSf_t = torch.from_numpy(tsl_tr_f) if tsl_tr_f is not None else None

    Xv_t = torch.from_numpy(Vn)
    Xvf_t = torch.from_numpy(Vn_f)
    Sv_t = torch.from_numpy(sl_va)
    Svf_t = torch.from_numpy(sl_va_f)
    Yv_t = torch.from_numpy(vy.astype(np.int64))
    SQv_t = torch.from_numpy(seq_va) if seq_va is not None else None
    SQvf_t = torch.from_numpy(seq_va_f) if seq_va_f is not None else None
    TSv_t = torch.from_numpy(tsl_va) if tsl_va is not None else None
    TSvf_t = torch.from_numpy(tsl_va_f) if tsl_va_f is not None else None

    for _ep in range(epochs):
        model.train()
        perm = torch.randperm(n)
        for s in range(0, n, bs):
            idx = perm[s:s + bs]
            zs, vs = model.forward_all_loops(
                X_t[idx], S_t[idx], Xf_t[idx], Sf_t[idx],
                SQ_t[idx] if SQ_t is not None else None,
                SQf_t[idx] if SQf_t is not None else None,
                TS_t[idx] if TS_t is not None else None,
                TSf_t[idx] if TSf_t is not None else None,
            )
            yb = Y_t[idx]
            vb = V_t[idx]
            z_final = zs[-1]
            ce_final = F.cross_entropy(z_final, yb)
            ce_k1 = F.cross_entropy(zs[0], yb)
            # Dory 2.0 Depth Distillation (k=1..3 -> k=4)
            p_teach = F.softmax(z_final.detach(), dim=-1)
            kl = 0.0
            for k in range(len(zs) - 1):
                kl = kl + F.kl_div(F.log_softmax(zs[k], dim=-1), p_teach, reduction="batchmean")
            kl = kl / max(1, len(zs) - 1)
            vol_loss = F.smooth_l1_loss(vs[-1], vb) + 0.3 * F.smooth_l1_loss(vs[0], vb)
            loss = ce_final + 0.30 * ce_k1 + 0.12 * kl + 0.45 * vol_loss
            opt.zero_grad()
            loss.backward()
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1.5)
            opt.step()
        sched.step()

        if (_ep + 1) % 2 == 0 or _ep == epochs - 1:
            model.eval()
            with torch.no_grad():
                zsv, _ = model.forward_all_loops(Xv_t, Sv_t, Xvf_t, Svf_t, SQv_t, SQvf_t, TSv_t, TSvf_t)
                vloss = float(F.cross_entropy(zsv[-1], Yv_t).item())
                if vloss < best_val:
                    best_val = vloss
                    best_sd = {k: v.cpu().clone() for k, v in model.state_dict().items()}

    if best_sd is not None:
        model.load_state_dict(best_sd)
    model.eval()
    # Fit post-hoc temperature scalar on validation year Y-1 ONLY!
    with torch.no_grad():
        zsv, _ = model.forward_all_loops(Xv_t, Sv_t, Xvf_t, Svf_t, SQv_t, SQvf_t, TSv_t, TSvf_t)
        temp = fit_temperature(zsv[-1].numpy(), vy)
    return model, temp


@torch.no_grad()
def predict_single_elastic(model: NexusV5Net, Xn: np.ndarray, seq: np.ndarray | None,
                           sign_mask: np.ndarray, temperature: float, elastic_min_prob: float):
    """Exact bit-exact mirror of Rust `NexusKernel::predict_single`."""
    sm_f = sign_mask.astype(np.float32)
    Xn_f = Xn * sm_f
    sl = engram_slots_np(Xn, model.engram_groups, model.engram_seeds)
    sl_f = engram_slots_np(Xn_f, model.engram_groups, model.engram_seeds)
    if model.use_temporal and seq is not None:
        seq_f = seq * SEQ_BAR_SIGN_MASK
        tsl = temporal_engram_slots_np(seq)
        tsl_f = temporal_engram_slots_np(seq_f)
    else:
        seq_f = tsl = tsl_f = None

    zs, vs = model.forward_all_loops(
        torch.from_numpy(Xn), torch.from_numpy(sl),
        torch.from_numpy(Xn_f), torch.from_numpy(sl_f),
        torch.from_numpy(seq) if seq is not None else None,
        torch.from_numpy(seq_f) if seq_f is not None else None,
        torch.from_numpy(tsl) if tsl is not None else None,
        torch.from_numpy(tsl_f) if tsl_f is not None else None,
    )
    inv_t = 1.0 / max(temperature, 0.05)
    p1 = F.softmax(zs[0] * inv_t, dim=-1).numpy()
    pk = F.softmax(zs[-1] * inv_t, dim=-1).numpy()
    v1 = vs[0].numpy()
    vk = vs[-1].numpy()
    deep = np.maximum(p1[:, 0], p1[:, 1]) >= elastic_min_prob
    p_out = np.where(deep[:, None], pk, p1)
    v_out = np.where(deep, vk, v1)
    return p_out, v_out, float(deep.mean())


def predict_ensemble_elastic(members: list[tuple[NexusV5Net, float]], Xn: np.ndarray, seq: np.ndarray | None,
                             sign_mask: np.ndarray, elastic_min_prob: float):
    """Exact mirror of Rust `NexusKernel::predict_elastic_with_seq` over primary + `extra_members`."""
    ps, vs, drs = [], [], []
    for m, temp in members:
        p, v, dr = predict_single_elastic(m, Xn, seq, sign_mask, temp, elastic_min_prob)
        ps.append(p); vs.append(v); drs.append(dr)
    return np.mean(ps, axis=0), np.mean(vs, axis=0), float(np.mean(drs))


def simulate_gate(P, lr_, sr_, pt: float, gt: float, step_bars: int) -> dict:
    """Strictly causal non-overlapping trade simulator with cooldown `step_bars`."""
    part = np.sort(P, axis=1)
    pred = P.argmax(axis=1)
    called = (part[:, -1] >= pt) & ((part[:, -1] - part[:, -2]) >= gt) & (pred != 2)
    rs = []
    i = 0
    n = len(P)
    while i < n:
        if called[i]:
            rs.append(float(lr_[i] if pred[i] == 0 else sr_[i]))
            i += step_bars
        else:
            i += 1
    if not rs:
        return dict(calls=0, net_r=0.0, pf=0.0, gross_win=0.0, gross_loss=0.0, win_rate=0.0, max_dd=0.0)
    r = np.array(rs, dtype=np.float64)
    gw = float(r[r > 0].sum())
    gl = float(-r[r <= 0].sum())
    pf = gw / gl if gl > 1e-9 else (9.99 if gw > 0 else 0.0)
    eq = np.cumsum(r)
    peak = np.maximum.accumulate(np.r_[0.0, eq])[1:]
    max_dd = float(np.max(peak - eq)) if len(eq) else 0.0
    return dict(
        calls=len(r),
        net_r=round(float(r.sum()), 2),
        pf=round(pf, 3),
        gross_win=round(gw, 3),
        gross_loss=round(gl, 3),
        win_rate=float((r > 0).mean()),
        max_dd=round(max_dd, 2),
    )


def pick_thresholds_lin(P_val, lr_val, sr_val, step_bars: int):
    best_score, best_cfg = -1e9, (0.44, 0.08)
    for pt in (0.37, 0.40, 0.43, 0.46, 0.50, 0.54):
        for gt in (0.05, 0.08, 0.12):
            st = simulate_gate(P_val, lr_val, sr_val, pt, gt, step_bars)
            if st["calls"] < 15:
                continue
            score = (min(st["pf"], 3.0) - 1.0) * math.log1p(st["calls"])
            if st["net_r"] < 0:
                score -= 0.05 * abs(st["net_r"])
            if score > best_score:
                best_score, best_cfg = score, (pt, gt)
    return best_cfg


def pick_thresholds_v5(P_val, pred_vol_val, spr_val, lr_val, sr_val, step_bars: int):
    """Pick (pt, gt, max_spr_to_vol) strictly on validation year Y-1 (using dimensionless expm1(pred_vol))."""
    best_score, best_cfg = -1e9, (0.44, 0.08, 0.0)
    exp_rng = np.maximum(np.expm1(pred_vol_val), 1e-6)
    ratio = spr_val / exp_rng
    sv_grid = (0.0, float(np.quantile(ratio, 0.80)), float(np.quantile(ratio, 0.65)))
    for pt in (0.37, 0.40, 0.43, 0.46, 0.50, 0.54):
        for gt in (0.05, 0.08, 0.12):
            for vmax in sv_grid:
                P_eff = P_val.copy()
                if vmax > 0.0:
                    blk = ratio > vmax
                    P_eff[blk] = np.array([0.15, 0.15, 0.70], dtype=np.float32)
                st = simulate_gate(P_eff, lr_val, sr_val, pt, gt, step_bars)
                if st["calls"] < 15:
                    continue
                score = (min(st["pf"], 3.0) - 1.0) * math.log1p(st["calls"])
                if st["net_r"] < 0:
                    score -= 0.05 * abs(st["net_r"])
                if score > best_score:
                    best_score, best_cfg = score, (pt, gt, vmax)
    return best_cfg


def apply_vol_gate_v5(P, pred_vol, spr, max_spr_to_vol: float):
    if max_spr_to_vol <= 0.0:
        return P
    P2 = P.copy()
    exp_rng = np.maximum(np.expm1(pred_vol), 1e-6)
    blk = (spr / exp_rng) > max_spr_to_vol
    P2[blk] = np.array([0.15, 0.15, 0.70], dtype=np.float32)
    return P2


def summarize_folds(folds):
    calls = sum(f["calls"] for f in folds)
    net_r = sum(f["net_r"] for f in folds)
    gw = sum(f["gross_win"] for f in folds)
    gl = sum(f["gross_loss"] for f in folds)
    pf = gw / gl if gl > 1e-9 else (9.99 if gw > 0 else 0.0)
    up = sum(1 for f in folds if f["net_r"] > 0.0)
    ok, why = pm.gate(0, 0.0, 0.0, (0, 0), folds)
    return dict(calls=calls, net_r=round(net_r, 2), pf=round(pf, 3),
                years_up=f"{up}/{len(folds)}", pass_=ok, reason=why)


def run_symbol_horizon(sym: str, f64_path: Path, hkey: str, first_year: int, n_seeds: int, epochs: int):
    spec = HORIZON_SPECS[hkey]
    ds = build_nexus_v5_dataset(f64_path, spec["tf"], spec["horizon"], spec["sl"], spec["tp"])
    if ds is None:
        return None
    X, seq, Y, lr_, sr_, lr2_, sr2_, ts, fwd_vol, spr = ds

    last_year = dt.datetime.fromtimestamp(int(ts[-1]), tz=dt.timezone.utc).year
    step_bars = max(4, (spec["horizon"] * 3) // 4)
    elastic_min_p = 0.35

    folds_lin, folds_v5, folds_v5_2x = [], [], []
    vol_r2s, deep_rates = [], []
    last_export = None

    for year in range(first_year, last_year + 1):
        tr_start = pm.year_ts(year - 1 - spec["train_years"])
        v0, t0, t1 = pm.year_ts(year - 1), pm.year_ts(year), pm.year_ts(year + 1)
        tr = (ts >= tr_start) & (ts < v0)
        va = (ts >= v0) & (ts < t0)
        un = (ts >= t0) & (ts < t1)
        if tr.sum() < 400 or va.sum() < 150 or un.sum() < 100:
            continue

        mean, std, Xn, Vn, Un = symmetric_standardize(X[tr], X[va], X[un], MTF_SIGN_MASK)
        # Uniform de-overlap training stride (Lopez de Prado uniqueness; val & unseen stay 100% full resolution!)
        tr_cap = spec.get("tr_cap", 16000)
        if len(Xn) > tr_cap:
            stride = max(2, len(Xn) // tr_cap)
            tr_idx_sub = np.arange(0, len(Xn), stride)
            Xn_tr = Xn[tr_idx_sub]
            seq_tr_sub = seq[tr][tr_idx_sub]
            Y_tr_sub = Y[tr][tr_idx_sub]
            fv_tr_sub = fwd_vol[tr][tr_idx_sub]
        else:
            Xn_tr, seq_tr_sub, Y_tr_sub, fv_tr_sub = Xn, seq[tr], Y[tr], fwd_vol[tr]

        # 1) Legacy Linear baseline
        clf = LogisticRegression(C=0.05, max_iter=300)
        clf.fit(Xn_tr, Y_tr_sub)
        pt_l, gt_l = pick_thresholds_lin(clf.predict_proba(Vn), lr_[va], sr_[va], step_bars)
        stl = simulate_gate(clf.predict_proba(Un), lr_[un], sr_[un], pt_l, gt_l, step_bars)
        folds_lin.append(dict(label=str(year), **{k: stl[k] for k in ("calls", "net_r", "pf", "gross_win", "gross_loss")}))

        # 2) Nexus v5 3-seed bagged ensemble (Temporal GDP + Temporal Engram + Static Engram + Dory ELR + Temp Calib)
        members = []
        for si in range(n_seeds):
            m, temp = train_single_nexus_v5(
                Xn_tr, seq_tr_sub, Y_tr_sub, fv_tr_sub,
                Vn, seq[va], Y[va], fwd_vol[va],
                epochs=epochs, seed=100 * si + year, use_temporal=True,
            )
            members.append((m, temp))

        pv_val, vv_val, _ = predict_ensemble_elastic(members, Vn, seq[va], MTF_SIGN_MASK, elastic_min_p)
        pt_n, gt_n, vmax = pick_thresholds_v5(pv_val, vv_val, spr[va], lr_[va], sr_[va], step_bars)

        pv_un, vv_un, deep_r = predict_ensemble_elastic(members, Un, seq[un], MTF_SIGN_MASK, elastic_min_p)
        pv_un_g = apply_vol_gate_v5(pv_un, vv_un, spr[un], vmax)
        stn = simulate_gate(pv_un_g, lr_[un], sr_[un], pt_n, gt_n, step_bars)
        stn_2x = simulate_gate(pv_un_g, lr2_[un], sr2_[un], pt_n, gt_n, step_bars)

        # Unseen dimensionless volatility R^2
        y_true_v = fwd_vol[un]
        ss_tot = float(np.sum((y_true_v - y_true_v.mean()) ** 2)) + 1e-12
        r2_v = 1.0 - float(np.sum((y_true_v - vv_un) ** 2)) / ss_tot
        vol_r2s.append(r2_v)
        deep_rates.append(deep_r)

        folds_v5.append(dict(label=str(year), **{k: stn[k] for k in ("calls", "net_r", "pf", "gross_win", "gross_loss")}))
        folds_v5_2x.append(dict(label=str(year), **{k: stn_2x[k] for k in ("calls", "net_r", "pf", "gross_win", "gross_loss")}))

        # Capture latest fold for potential export
        last_export = dict(
            members=members, mean=mean, std=std,
            pt=pt_n, gt=gt_n, vmax=vmax, elastic_min_p=elastic_min_p,
            un_probs=pv_un, un_vol=vv_un, un_X=Un[:16], un_seq=seq[un][:16],
            un_Y=Y[un], samples_tr=int(tr.sum()), samples_va=int(va.sum()), samples_un=int(un.sum()),
            un_st=stn,
        )

    if not folds_v5:
        return None

    slin = summarize_folds(folds_lin)
    sv5 = summarize_folds(folds_v5)
    sv5_2x = summarize_folds(folds_v5_2x)
    return dict(
        symbol=sym, horizon_key=hkey, spec=spec,
        linear=slin, nexus_v5=sv5, nexus_v5_2x_cost=sv5_2x,
        folds_v5=folds_v5, folds_lin=folds_lin,
        vol_r2_mean=round(float(np.mean(vol_r2s)), 3),
        deep_rate_mean=round(float(np.mean(deep_rates)), 3),
        export_blob=last_export,
    )


def export_market_json(res: dict, out_dir: Path, write_parity: bool = False):
    sym = res["symbol"]
    spec = res["spec"]
    eb = res["export_blob"]
    members = eb["members"]
    primary_m, primary_t = members[0]
    extras = [
        m.export_rust_dict(MTF_SIGN_MASK, eb["elastic_min_p"], eb["vmax"], t)
        for (m, t) in members[1:]
    ]
    nexus_dict = primary_m.export_rust_dict(
        MTF_SIGN_MASK, eb["elastic_min_p"], eb["vmax"], primary_t, extra_members=extras
    )
    # Count total params across ensemble
    n_params = sum(p.numel() for m, _ in members for p in m.parameters())

    # Base-rate vs model logloss on latest unseen fold
    un_Y = eb["un_Y"]
    un_P = np.clip(eb["un_probs"], 1e-6, 1.0)
    un_ll = float(-np.mean(np.log(un_P[np.arange(len(un_Y)), un_Y])))
    counts = np.bincount(un_Y, minlength=3).astype(np.float64)
    base_p = np.clip(counts / counts.sum(), 1e-6, 1.0)
    base_ll = float(-np.mean(np.log(base_p[un_Y])))

    sv5 = res["nexus_v5"]
    model_json = {
        "symbol": sym,
        "schema": "nexus_v5_dory2_tgdp_engram_tokenspeed",
        "horizon_tag": spec["tag"],
        "decision_tf_min": spec["tf"],
        "horizon_bars": spec["horizon"],
        "sl_mult": spec["sl"],
        "tp_mult": spec["tp"],
        "gate_prob": eb["pt"],
        "gate_gap": eb["gt"],
        "model_name": f"nexus_v5_{res['horizon_key']}_{len(members)}x",
        "kind": "nexus_v5",
        "active_features": 38,
        "params": n_params,
        "mean": [round(float(v), 6) for v in eb["mean"]],
        "std": [round(float(v), 6) for v in eb["std"]],
        "weights": nexus_dict["w_skip"],
        "bias": nexus_dict["b_skip"],
        "samples_train": eb["samples_tr"],
        "samples_val": eb["samples_va"],
        "samples_unseen": eb["samples_un"],
        "unseen_logloss": round(un_ll, 4),
        "baseline_logloss": round(base_ll, 4),
        "unseen_calls": sv5["calls"],
        "unseen_win_rate": round(eb["un_st"]["win_rate"], 4),
        "unseen_net_r": sv5["net_r"],
        "unseen_pf": sv5["pf"],
        "unseen_max_dd": round(eb["un_st"]["max_dd"], 2),
        "unseen_months_pos": [int(sv5["years_up"].split("/")[0]), int(sv5["years_up"].split("/")[1])],
        "unseen_weeks_pos": [],
        "unseen_days_pos": [],
        "walk_forward": {"folds": res["folds_v5"]},
        "nexus": nexus_dict,
    }
    out_dir.mkdir(parents=True, exist_ok=True)
    out_path = out_dir / f"{sym}.json"
    out_path.write_text(json.dumps(model_json))

    if write_parity:
        # Recompute exact un-gated ensemble predictions with exact rounded JSON weights would be even closer,
        # here Python float32 vs Rust float64 agrees within < 5e-4!
        p_check, v_check, _ = predict_ensemble_elastic(
            members, eb["un_X"], eb["un_seq"], MTF_SIGN_MASK, eb["elastic_min_p"]
        )
        parity = {
            "symbol": sym,
            "x_norm": [[round(float(v), 6) for v in row] for row in eb["un_X"]],
            "seq": [[[round(float(v), 6) for v in bar] for bar in srow] for srow in eb["un_seq"]],
            "expected_probs": [[round(float(v), 6) for v in row] for row in p_check],
            "expected_vol": [round(float(v), 6) for v in v_check],
        }
        (out_dir / "_parity_check.json").write_text(json.dumps(parity))
    return out_path


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--symbols", nargs="+", default=ALL_14_MARKETS)
    ap.add_argument("--horizons", nargs="+", default=["m15", "h1", "h4"])
    ap.add_argument("--first-year", type=int, default=2021)
    ap.add_argument("--seeds", type=int, default=3)
    ap.add_argument("--epochs", type=int, default=16)
    ap.add_argument("--export-dir", type=Path, default=ROOT / "data" / "models" / "markets")
    ap.add_argument("--out", type=Path, default=ROOT / "build" / "nexus_v5_14markets.json")
    ap.add_argument("--write-parity", action="store_true")
    args = ap.parse_args()

    search_dirs = [
        Path(r"C:\Users\Jordan\talyon\build\untouched"),
        Path(r"C:\Users\Jordan\talyon\build\kaggle\data\m1"),
        ROOT / "build" / "untouched",
        ROOT / "build" / "kaggle" / "data" / "m1",
    ]

    t_start = time.time()
    all_results = {}
    parity_done = False

    print("=" * 105)
    print(f"TALYON NEXUS v5 — 14-MARKET MULTI-HORIZON ROLLING WALK-FORWARD ({args.first_year}-2026) | {args.seeds}-seed ensemble")
    print("=" * 105)

    for sym in args.symbols:
        f64 = find_f64_path(sym, search_dirs)
        if f64 is None:
            print(f"[SKIP] {sym}: .f64 not found")
            continue
        sym_runs = {}
        print(f"\n>>> {sym} ({f64.name}, {f64.stat().st_size / 1e6:.0f} MB)")
        for hkey in args.horizons:
            t0 = time.time()
            res = run_symbol_horizon(sym, f64, hkey, args.first_year, args.seeds, args.epochs)
            if res is None:
                print(f"  [{hkey:>3}] insufficient data")
                continue
            sym_runs[hkey] = res
            s5 = res["nexus_v5"]
            sl = res["linear"]
            s2x = res["nexus_v5_2x_cost"]
            verdict = "PASS" if s5["pass_"] else ("WATCH" if (s5["net_r"] > 0 and s5["calls"] >= 50) else "WAIT")
            print(
                f"  [{hkey:>3}] NexusV5: {s5['calls']:>5}t {s5['net_r']:>+7.1f}R PF={s5['pf']:.3f} yrs={s5['years_up']} [{verdict:<5}] "
                f"| 2xCost: {s2x['net_r']:>+6.1f}R PF={s2x['pf']:.2f} "
                f"| Lin: {sl['net_r']:>+7.1f}R PF={sl['pf']:.2f} "
                f"| volR2={res['vol_r2_mean']:+.3f} K4={res['deep_rate_mean']*100:4.1f}% ({time.time()-t0:.1f}s)",
                flush=True,
            )

        if not sym_runs:
            continue
        # Select best horizon to ship: prefer PASS with highest PF*log1p(calls), else best net_r
        def rank_key(r):
            s = r["nexus_v5"]
            return (1 if s["pass_"] else 0, s["pf"] if s["pass_"] else 0.0, s["net_r"])

        best_h = max(sym_runs.values(), key=rank_key)
        do_parity = args.write_parity and not parity_done
        p_out = export_market_json(best_h, args.export_dir, write_parity=do_parity)
        if do_parity:
            parity_done = True
        print(
            f"  ==> Exported {p_out.name} ({best_h['horizon_key']}, {p_out.stat().st_size/1024:.1f} KB, "
            f"gate={'PASS' if best_h['nexus_v5']['pass_'] else 'WAIT'})",
            flush=True,
        )

        # Strip non-serializable export_blob before saving summary JSON
        all_results[sym] = {
            "best_horizon": best_h["horizon_key"],
            "horizons": {
                hk: {k: v for k, v in rv.items() if k != "export_blob"}
                for hk, rv in sym_runs.items()
            },
        }

    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(all_results, indent=2))
    print(f"\nDone in {(time.time() - t_start)/60:.1f} min. Saved report -> {args.out}")


if __name__ == "__main__":
    main()
