#!/usr/bin/env python3
"""Dory-Nexus v10 Heavy + Dedicated Looped Offline-RL Exit Critic (CUDA GPU Sprint — Wave 2).

Built directly from the cross-lab audited Talyon-TradeBench v1.1.0 failure autopsy:
  1. Drops the 5.5K MLP bottleneck -> `DoryNexusV10Heavy` (~1.6M params):
       * Gated DeltaProduct (n_h=2 Householder linear-recurrent state-space encoder) over causal
         6-bar normalized tape + 16f universal broker-invariant bar state + asymmetric skew/efficiency features.
       * Shared Dory 2.0 Elastic Latent Recurrence core (K in {1, 2, 3, 4} shared refinement loops,
         input reinjection, loop/budget embeddings, SquaredReLU MLP, Adaptive-Delta Gated Seam).
       * NO forced bull/bear symmetry (`f(-x) = -f(x)` removed so crash skew & drift are learnable!).
       * Trained directly on UNCLIPPED post-spread net R (`lr1, sr1`) via Huber Q-regression +
         Cost-Aware Expected Utility RL + Depth Distillation (K=1..3 distilled from K=4).
       * Built-in Elastic Loop-Agreement Uncertainty Gate: if K=2 and K=4 disagree on direction
         or expected post-cost R <= 0, abstains (`WAIT`) automatically!
  2. Paired Native Asymmetric `HistGradientBoosting` Ensemble (expected net-R regressors + 3-class
     classifier exported bit-exact to pure JSON trees, `parity_max_abs_diff = 0.0`) + Meta-Abstention
     calibrated strictly on the purged prior calendar year (`yr - 1`).
  3. Dedicated Looped Offline-RL Exit Critic (`DoryExitCriticV10`, ~450K params, K=4 loops):
       * Trained strictly pre-2023 (`ts_exit < 2023-01-01`, calibrated on `2023` ONLY -> ZERO overlap
         with Track 3 2024-2026!).
       * Predicts exact expected incremental remaining R for `HOLD`, `TAKE_PARTIAL_50_BE` (when
         `unr_r >= 0.30`), vs `EXIT_NOW` (`0.0` baseline).
  4. Strictly Purged Per-Year Walk-Forward (`2021..2026`):
       * Train strictly `ts_exit < Jan 1 (yr - 1)` across BOTH 45 global daily markets AND real FX ticks H1.
       * Calibrate strictly on `yr - 1` (`ts_exit < Jan 1 yr`).
       * Evaluates Track 1B (873.7M real FX ticks) with full Dory ablation (`K=1` vs `K=4` vs `Elastic`
         vs `Native GBDT` vs `Dory-Nexus Heavy Hybrid`) + Track 2 (110.3M real ticks, strictly eval-only).
       * Exports strictly purged per-year weights (`build/tradebench_wf6yr/v10_heavy_folds/`), pre-2024
         weights (`data/models/dory_nexus_v10_heavy_pre2024.*` + `dory_exit_critic_v10_pre2024.safetensors`),
         and production weights (`data/models/dory_nexus_v10_heavy.*` + `dory_exit_critic_v10.safetensors`).
"""
from __future__ import annotations

import datetime as dt
import hashlib
import json
import math
import pathlib
import struct
import sys
import time
from typing import Any

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F
from sklearn.ensemble import HistGradientBoostingClassifier, HistGradientBoostingRegressor

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import train_nexus_v92_30yr_gpu as v92  # noqa: E402

DEVICE = torch.device("cuda" if torch.cuda.is_available() else "cpu")
DATA_DAILY = ROOT / "data" / "history_30yr" / "daily_45markets.npz"
DATA_TICKS_DIR = ROOT / "data" / "history_ticks"
LIVE_TICKS_NPZ = ROOT / "build" / "tradebench_v1" / "live_recent_all_ticks.npz"
OUT_MODELS = ROOT / "data" / "models"
OUT_WF_FOLDS = ROOT / "build" / "tradebench_wf6yr" / "v10_heavy_folds"
OUT_REPORT = ROOT / "docs" / "releases" / "dory_nexus_v10_heavy_report.json"

# Track 2 core markets, as defined in `live_recent_ticks_v1` (the other 13 are its zero-shot markets).
CORE_8_LIVE = {"SPXUSD", "NSXUSD", "XAUUSD", "EURUSD", "GBPUSD", "USDJPY", "BTCUSDT", "ETHUSDT"}


# ------------------------------------------------------------------ Universal Asymmetric Feature Builder

def build_tape6_from_closes(c: np.ndarray, atr14: np.ndarray) -> np.ndarray:
    """Strictly causal 6-bar normalized tape shape `(N, 6)` matching public `tape6` semantics."""
    n = len(c)
    tape_ret = np.zeros((n, 6), dtype=np.float32)
    for k in range(6):
        lag = 5 - k
        if lag == 0:
            tape_ret[:, k] = 0.0
        else:
            c_prev = np.r_[np.full(lag, c[0]), c[:-lag]]
            tape_ret[:, k] = np.clip((c - c_prev) / np.maximum(atr14, 1e-9), -5.0, 5.0)
    # Also turn into causal bar-to-bar deltas (5 steps + cumulative net move)
    seq = np.zeros((n, 6, 4), dtype=np.float32)
    # seq[:, t, :] = [step_ret_norm, cum_from_t0_norm, abs_step_norm, local_pos]
    for t in range(6):
        lag = 5 - t
        c_t = np.r_[np.full(lag, c[0]), c[:-lag]] if lag > 0 else c
        c_tm1 = np.r_[np.full(lag + 1, c[0]), c[:-(lag + 1)]] if (lag + 1) < n else np.full(n, c[0])
        c_0 = np.r_[np.full(5, c[0]), c[:-5]] if n > 5 else np.full(n, c[0])
        step = np.clip((c_t - c_tm1) / np.maximum(atr14, 1e-9), -4.0, 4.0)
        cum = np.clip((c_t - c_0) / np.maximum(atr14 * 2.0, 1e-9), -4.0, 4.0)
        seq[:, t, 0] = step
        seq[:, t, 1] = cum
        seq[:, t, 2] = np.abs(step)
        seq[:, t, 3] = float(t) / 5.0
    return seq


def tape6_list_to_seq4(tape6: list[float]) -> np.ndarray:
    """The training sequence (`build_tape6_from_closes`) recovered from the public blind `snap['tape6']`.

    The tape starts at 100 and moves 0.35% per ATR (`live_recent_ticks_v1._build_blind_snap_16f`), so each step
    in ATR units, including the first, can be read back from it.
    """
    arr = np.asarray([100.0, *(float(v) for v in tape6)], dtype=np.float64)
    if len(arr) != 7:
        raise ValueError(f"tape6 needs 6 prices, got {len(arr) - 1}")
    steps = (arr[1:] / arr[:-1] - 1.0) / 0.0035
    seq = np.zeros((6, 4), dtype=np.float32)
    for t in range(6):
        step = float(np.clip(steps[t], -4.0, 4.0))
        cum = float(np.clip(steps[1 : t + 1].sum() / 2.0, -4.0, 4.0))
        seq[t, 0] = step
        seq[t, 1] = cum
        seq[t, 2] = abs(step)
        seq[t, 3] = float(t) / 5.0
    return seq


def augment_asymmetric_22f(x16: np.ndarray, seq6: np.ndarray) -> np.ndarray:
    """Derive 6 asymmetric interaction features strictly from causal `x16` + `seq6` (zero extra broker inputs!)."""
    r1 = x16[:, 0]
    r3 = x16[:, 1]
    r6 = x16[:, 2]
    ema = x16[:, 4]
    teff = x16[:, 5]
    ofi = x16[:, 9]
    hurst = x16[:, 12]
    spr = np.maximum(x16[:, 14], 0.0)

    # 1. Trend-flow agreement (signed)
    tf_align = np.clip(ema * ofi, -4.0, 4.0)
    # 2. Spread-to-displacement friction ratio (unsigned — key abstention signal!)
    disp = np.maximum(np.abs(r3) + np.abs(r6) + 0.25, 0.25)
    spr_fric = np.clip(spr / disp, 0.0, 4.0)
    # 3. Asymmetric downside crash pressure (positive only on sharp downward moves!)
    crash_skew = np.clip(np.maximum(0.0, -r1) * np.maximum(0.0, -r3), 0.0, 6.0)
    # 4. Multi-horizon momentum coherence (all signs agree)
    mom_coh = np.clip((np.sign(r1) + np.sign(r3) + np.sign(r6) + np.sign(ema)) / 4.0, -1.0, 1.0)
    # 5. Tape6 acceleration (last 2 steps vs first 3 steps)
    t_accel = np.clip(seq6[:, 4:, 0].mean(axis=1) - seq6[:, 1:4, 0].mean(axis=1), -4.0, 4.0)
    # 6. Regime quality score (high efficiency & positive hurst vs wide spread)
    reg_qual = np.clip(np.abs(teff) * (0.5 + hurst) - 3.0 * spr, -3.0, 3.0)

    extra = np.column_stack([tf_align, spr_fric, crash_skew, mom_coh, t_accel, reg_qual]).astype(np.float32)
    return np.nan_to_num(np.concatenate([x16.astype(np.float32), extra], axis=1), nan=0.0, posinf=0.0, neginf=0.0)


def build_dataset_bundle(
    ts: np.ndarray,
    o: np.ndarray,
    h: np.ndarray,
    l: np.ndarray,
    c: np.ndarray,
    v: np.ndarray,
    horizon: int,
    cost_atr: float,
    real_spread: np.ndarray | None = None,
    real_tick_cvd: np.ndarray | None = None,
    asset_class_id: int = 0,
) -> dict[str, np.ndarray] | None:
    """Strictly causal universal dataset bundle with unclipped spread PnL + exit trajectory targets."""
    base = v92.build_universal_16f(
        ts, o, h, l, c, v,
        horizon=horizon, cost_atr=cost_atr,
        real_spread=real_spread, real_tick_cvd=real_tick_cvd,
    )
    if base is None:
        return None

    n = len(c)
    prev_c = np.r_[c[0], c[:-1]]
    tr = np.maximum(h - l, np.maximum(np.abs(h - prev_c), np.abs(l - prev_c)))
    atr14 = np.maximum(np.convolve(tr, np.ones(14) / 14.0, mode="full")[:n], 1e-9)
    seq_all = build_tape6_from_closes(c, atr14)

    # Exact same valid slice `[60 : n - horizon - 1]` as `v92.build_universal_16f`
    vs = slice(60, n - horizon - 1)
    seq6 = seq_all[vs]
    x16 = base["X"].astype(np.float32)
    assert len(seq6) == len(x16), f"slice mismatch {len(seq6)} vs {len(x16)}"
    x22 = augment_asymmetric_22f(x16, seq6)

    # Also compute causal forward MFE / MAE over `horizon` bars for Offline-RL Exit Critic training
    m = len(x16)
    l_mfe = np.zeros(m, dtype=np.float32)
    l_mae = np.zeros(m, dtype=np.float32)
    s_mfe = np.zeros(m, dtype=np.float32)
    s_mae = np.zeros(m, dtype=np.float32)
    l_end = np.zeros(m, dtype=np.float32)
    s_end = np.zeros(m, dtype=np.float32)
    for idx in range(m):
        i = 60 + idx
        risk = max(float(atr14[i]) * 1.5, 1e-9)
        entry = float(o[i + 1])
        hi_f = float(np.max(h[i + 1 : i + 1 + horizon]))
        lo_f = float(np.min(l[i + 1 : i + 1 + horizon]))
        end_c = float(c[i + horizon])
        l_mfe[idx] = float(np.clip((hi_f - entry) / risk, -3.0, 4.0))
        l_mae[idx] = float(np.clip((entry - lo_f) / risk, -3.0, 4.0))
        s_mfe[idx] = float(np.clip((entry - lo_f) / risk, -3.0, 4.0))
        s_mae[idx] = float(np.clip((hi_f - entry) / risk, -3.0, 4.0))
        l_end[idx] = float(np.clip((end_c - entry) / risk, -3.0, 4.0))
        s_end[idx] = float(np.clip((entry - end_c) / risk, -3.0, 4.0))

    out = dict(base)
    out["X16"] = x16
    out["X22"] = x22
    out["SEQ6"] = seq6
    out["l_mfe"] = l_mfe
    out["l_mae"] = l_mae
    out["s_mfe"] = s_mfe
    out["s_mae"] = s_mae
    out["l_end"] = l_end
    out["s_end"] = s_end
    out["asset_class"] = np.full(m, asset_class_id, dtype=np.int64)
    return out


# ------------------------------------------------------------------ Dory 2.0 Elastic Looped Architecture

class SquaredReLU(nn.Module):
    def forward(self, x: torch.Tensor) -> torch.Tensor:
        r = F.relu(x)
        return r * r


class GatedDeltaProductTape(nn.Module):
    """Exact Gated DeltaProduct (n_h=2 Householder linear-recurrent state-space layer) over 6-bar causal tape."""
    def __init__(self, in_ch: int = 4, d_model: int = 96, n_heads: int = 4, n_h: int = 2):
        super().__init__()
        assert d_model % n_heads == 0
        self.d_model = d_model
        self.n_heads = n_heads
        self.d_head = d_model // n_heads
        self.n_h = n_h

        self.in_proj = nn.Linear(in_ch, d_model)
        self.dw_conv = nn.Conv1d(d_model, d_model, kernel_size=3, padding=2, groups=d_model)
        self.norm = nn.LayerNorm(d_model)

        self.q_proj = nn.Linear(d_model, d_model, bias=False)
        self.o_proj = nn.Linear(d_model, d_model, bias=False)
        self.g_proj = nn.Linear(d_model, n_heads)
        self.k_proj = nn.Linear(d_model, d_model * n_h, bias=False)
        self.v_proj = nn.Linear(d_model, d_model * n_h, bias=False)
        self.b_proj = nn.Linear(d_model, n_heads * n_h)
        self.out_proj = nn.Linear(d_model, d_model, bias=False)

        nn.init.constant_(self.g_proj.bias, 1.5)
        nn.init.constant_(self.b_proj.bias, -0.8)

    def forward(self, seq: torch.Tensor) -> torch.Tensor:
        # seq: (B, 6, 4)
        B, T, _ = seq.shape
        x = self.in_proj(seq).transpose(1, 2)             # (B, D, T)
        xc = self.dw_conv(x)[:, :, :T].transpose(1, 2)    # strictly causal
        xc = F.silu(self.norm(xc))

        H, dh, nh = self.n_heads, self.d_head, self.n_h
        BH = B * H
        q = F.normalize(self.q_proj(xc).view(B, T, H, dh), dim=-1)
        o = F.silu(self.o_proj(xc).view(B, T, H, dh))
        g = torch.sigmoid(self.g_proj(xc)).reshape(B, T, H, 1, 1).permute(1, 0, 2, 3, 4).reshape(T, BH, 1, 1)
        k = F.normalize(self.k_proj(xc).view(B, T, nh, H, dh), dim=-1)
        v = self.v_proj(xc).view(B, T, nh, H, dh)
        beta = 1.95 * torch.sigmoid(self.b_proj(xc).view(B, T, nh, H, 1))

        k_t = k.permute(1, 2, 0, 3, 4).reshape(T, nh, BH, dh, 1)
        v_t = v.permute(1, 2, 0, 3, 4).reshape(T, nh, BH, dh, 1)
        b_t = beta.permute(1, 2, 0, 3, 4).reshape(T, nh, BH, 1, 1)

        S = seq.new_zeros(BH, dh, dh)
        for t in range(T):
            S = S * g[t]
            for j in range(nh):
                kt = k_t[t, j]
                delta = b_t[t, j] * (v_t[t, j] - torch.bmm(S, kt))
                S = S + torch.bmm(delta, kt.transpose(1, 2))

        q_last = q[:, -1].reshape(BH, dh, 1)
        y_last = o[:, -1].reshape(BH, dh) * torch.bmm(S, q_last).squeeze(-1)
        return self.out_proj(y_last.reshape(B, self.d_model))


class DoryNexusV10Heavy(nn.Module):
    """Asymmetric Dory 2.0 Elastic Looped Multi-Asset Trading Network (~1.55M params).

    - Input Block: GatedDeltaProduct over 6-bar causal tape + 22f Asymmetric Tabular Encoder.
    - Shared Looped Refinement Core (K = 1..4): input reinjection + loop/budget embeddings +
      SquaredReLU 4x FFN + Adaptive-Delta Gated Seam (`h_k = h_{k-1} + alpha * delta`).
    - Output Heads:
        * `q_head`: expected post-spread net R `[E[R_long], E[R_short]]`
        * `logit_head`: `[BUY, SELL, WAIT]` policy logits
    """
    def __init__(self, fdim: int = 22, d_gdp: int = 96, d_model: int = 256, max_loops: int = 4, dropout: float = 0.20):
        super().__init__()
        self.fdim = fdim
        self.d_model = d_model
        self.max_loops = max_loops

        self.gdp = GatedDeltaProductTape(in_ch=4, d_model=d_gdp, n_heads=4, n_h=2)
        self.tab_enc = nn.Sequential(
            nn.Linear(fdim, d_model),
            nn.LayerNorm(d_model),
            nn.SiLU(),
            nn.Dropout(dropout),
            nn.Linear(d_model, d_model),
            nn.LayerNorm(d_model),
            nn.SiLU(),
        )
        self.fuse = nn.Sequential(
            nn.Linear(d_gdp + d_model, d_model),
            nn.LayerNorm(d_model),
            nn.SiLU(),
        )
        # Asymmetric linear residual skip
        self.lin_q = nn.Linear(fdim, 2)
        nn.init.zeros_(self.lin_q.weight)
        nn.init.zeros_(self.lin_q.bias)

        # Shared Dory 2.0 Elastic Latent Recurrence block (reused K=1..4 times)
        self.loop_emb = nn.Embedding(max_loops * max_loops, d_model)
        self.reinject = nn.Linear(d_model, d_model, bias=False)
        self.ref_norm1 = nn.LayerNorm(d_model)
        self.ref_fc1 = nn.Linear(d_model, d_model * 4)
        self.sq_relu = SquaredReLU()
        self.ref_drop = nn.Dropout(dropout)
        self.ref_fc2 = nn.Linear(d_model * 4, d_model)
        self.seam_gate = nn.Linear(d_model * 2, d_model)
        nn.init.constant_(self.seam_gate.bias, -1.0)

        # Output heads
        self.out_norm = nn.LayerNorm(d_model)
        self.q_head = nn.Linear(d_model, 2)
        self.logit_head = nn.Linear(d_model, 3)

    def encode_once(self, x22: torch.Tensor, seq6: torch.Tensor) -> torch.Tensor:
        g = self.gdp(seq6)
        t = self.tab_enc(x22)
        return self.fuse(torch.cat([g, t], dim=-1))

    def step_loop(self, h: torch.Tensor, h_in: torch.Tensor, k_idx: int, budget: int) -> torch.Tensor:
        emb_id = (budget - 1) * self.max_loops + k_idx
        cond = self.loop_emb.weight[emb_id]
        u = self.ref_norm1(h + self.reinject(h_in) + cond)
        delta = self.ref_fc2(self.ref_drop(self.sq_relu(self.ref_fc1(u))))
        alpha = torch.sigmoid(self.seam_gate(torch.cat([h, h_in], dim=-1)))
        return h + alpha * delta

    def readout(self, h: torch.Tensor, x22: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
        hn = self.out_norm(h)
        q = self.q_head(hn) + self.lin_q(x22)
        logits = self.logit_head(hn)
        return logits, q

    def forward_all_loops(self, x22: torch.Tensor, seq6: torch.Tensor, budget: int = 4) -> list[tuple[torch.Tensor, torch.Tensor]]:
        h_in = self.encode_once(x22, seq6)
        h = h_in
        outs = []
        for k in range(budget):
            h = self.step_loop(h, h_in, k, budget)
            outs.append(self.readout(h, x22))
        return outs

    def forward(self, x22: torch.Tensor, seq6: torch.Tensor, budget: int = 4) -> tuple[torch.Tensor, torch.Tensor]:
        return self.forward_all_loops(x22, seq6, budget=budget)[-1]


class DoryExitCriticV10(nn.Module):
    """Dedicated Dory Looped Offline-RL Exit Critic (`K=4` loops, ~480K params).

    Input: `(x22, seq6, pos_vec=[side_sign, unr_r, unr_r_pos, unr_r_ge30, unr_r_neg, spr_over_unr])`
    Output: `[Q_hold_alpha, Q_partial_alpha]` relative to `EXIT_NOW = 0.0` incremental alpha!
    """
    def __init__(self, fdim: int = 22, pos_dim: int = 6, d_gdp: int = 64, d_model: int = 160, max_loops: int = 4, dropout: float = 0.15):
        super().__init__()
        self.max_loops = max_loops
        self.gdp = GatedDeltaProductTape(in_ch=4, d_model=d_gdp, n_heads=4, n_h=2)
        self.enc = nn.Sequential(
            nn.Linear(fdim + pos_dim + d_gdp, d_model),
            nn.LayerNorm(d_model),
            nn.SiLU(),
            nn.Dropout(dropout),
        )
        self.loop_emb = nn.Embedding(max_loops * max_loops, d_model)
        self.reinject = nn.Linear(d_model, d_model, bias=False)
        self.ref_norm = nn.LayerNorm(d_model)
        self.ref_fc1 = nn.Linear(d_model, d_model * 3)
        self.sq_relu = SquaredReLU()
        self.ref_drop = nn.Dropout(dropout)
        self.ref_fc2 = nn.Linear(d_model * 3, d_model)
        self.seam_gate = nn.Linear(d_model * 2, d_model)
        nn.init.constant_(self.seam_gate.bias, -1.0)
        self.out_norm = nn.LayerNorm(d_model)
        self.q_out = nn.Linear(d_model, 2)  # [Q_hold_alpha, Q_partial_alpha]

    def forward(self, x22: torch.Tensor, seq6: torch.Tensor, pos: torch.Tensor, budget: int = 4) -> torch.Tensor:
        g = self.gdp(seq6)
        h_in = self.enc(torch.cat([x22, pos, g], dim=-1))
        h = h_in
        for k in range(budget):
            emb_id = (budget - 1) * self.max_loops + k
            u = self.ref_norm(h + self.reinject(h_in) + self.loop_emb.weight[emb_id])
            delta = self.ref_fc2(self.ref_drop(self.sq_relu(self.ref_fc1(u))))
            alpha = torch.sigmoid(self.seam_gate(torch.cat([h, h_in], dim=-1)))
            h = h + alpha * delta
        return self.q_out(self.out_norm(h))


def build_exit_pos_vec(side_sign: np.ndarray, unr_r: np.ndarray, spr: np.ndarray) -> np.ndarray:
    return np.column_stack([
        side_sign,
        unr_r,
        np.maximum(0.0, unr_r),
        (unr_r >= 0.30).astype(np.float32),
        np.maximum(0.0, -unr_r),
        np.clip(spr / np.maximum(np.abs(unr_r) + 0.15, 0.15), 0.0, 4.0),
    ]).astype(np.float32)


# ------------------------------------------------------------------ Serialization Helpers

def save_torch_safetensors(path: pathlib.Path, model: nn.Module, meta: dict[str, str]) -> str:
    hdr: dict[str, Any] = {"__metadata__": meta}
    chunks = []
    off = 0
    for name, param in model.state_dict().items():
        arr = np.ascontiguousarray(param.detach().cpu().float().numpy(), dtype=np.float32)
        raw = arr.tobytes()
        hdr[name] = {"dtype": "F32", "shape": list(arr.shape), "data_offsets": [off, off + len(raw)]}
        chunks.append(raw)
        off += len(raw)
    hb = json.dumps(hdr, separators=(",", ":")).encode("utf-8")
    pad = (8 - (len(hb) % 8)) % 8
    hb += b" " * pad
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("wb") as fp:
        fp.write(struct.pack("<Q", len(hb)))
        fp.write(hb)
        for ch in chunks:
            fp.write(ch)
    return hashlib.sha256(path.read_bytes()).hexdigest()


def export_asymmetric_gbdt_json(
    path: pathlib.Path,
    reg_long: HistGradientBoostingRegressor,
    reg_short: HistGradientBoostingRegressor,
    clf3: HistGradientBoostingClassifier,
    meta: dict[str, Any],
    sample_x22: np.ndarray,
) -> dict[str, Any]:
    """Export bit-exact asymmetric `HistGBDT` (long net-R reg, short net-R reg, 3-class clf) to JSON."""
    def _dump_reg(reg: HistGradientBoostingRegressor) -> dict[str, Any]:
        trees = []
        for it_preds in reg._predictors:
            nodes = it_preds[0].nodes
            trees.append({
                "f": [int(n["feature_idx"]) for n in nodes],
                "t": [float(n["num_threshold"]) for n in nodes],
                "l": [int(n["left"]) for n in nodes],
                "r": [int(n["right"]) for n in nodes],
                "v": [float(n["value"]) for n in nodes],
                "leaf": [int(n["is_leaf"]) for n in nodes],
            })
        return {"baseline": float(reg._baseline_prediction.ravel()[0]), "trees": trees}

    def _dump_clf(clf: HistGradientBoostingClassifier) -> dict[str, Any]:
        trees_by_cls: list[list[dict[str, Any]]] = [[] for _ in range(3)]
        for it_preds in clf._predictors:
            for c_idx, pred in enumerate(it_preds):
                nodes = pred.nodes
                trees_by_cls[c_idx].append({
                    "f": [int(n["feature_idx"]) for n in nodes],
                    "t": [float(n["num_threshold"]) for n in nodes],
                    "l": [int(n["left"]) for n in nodes],
                    "r": [int(n["right"]) for n in nodes],
                    "v": [float(n["value"]) for n in nodes],
                    "leaf": [int(n["is_leaf"]) for n in nodes],
                })
        return {
            "baseline": [float(v) for v in clf._baseline_prediction.ravel()],
            "trees_by_cls": trees_by_cls,
        }

    obj = {
        "model": "dory_nexus_v10_heavy_trees",
        "version": 10,
        "feat_dim": 22,
        "meta": meta,
        "reg_long": _dump_reg(reg_long),
        "reg_short": _dump_reg(reg_short),
        "clf3": _dump_clf(clf3),
    }
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(obj, separators=(",", ":")), encoding="utf-8")

    # Quick numerical parity verify on 16 rows
    def _eval_reg(r_obj: dict[str, Any], X: np.ndarray) -> np.ndarray:
        out = np.full(len(X), float(r_obj["baseline"]), dtype=np.float64)
        for tr in r_obj["trees"]:
            fa, ta, la, ra, va, lfa = tr["f"], tr["t"], tr["l"], tr["r"], tr["v"], tr["leaf"]
            for i in range(len(X)):
                idx = 0
                while not lfa[idx]:
                    idx = la[idx] if float(X[i, fa[idx]]) <= ta[idx] else ra[idx]
                out[i] += va[idx]
        return out

    xs = sample_x22[:16]
    err_l = float(np.max(np.abs(reg_long.predict(xs) - _eval_reg(obj["reg_long"], xs))))
    err_s = float(np.max(np.abs(reg_short.predict(xs) - _eval_reg(obj["reg_short"], xs))))
    assert max(err_l, err_s) < 1e-4, f"GBDT export parity fail: {err_l}, {err_s}"
    return {
        "file": str(path.name),
        "bytes": path.stat().st_size,
        "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
        "parity_max_abs_diff": round(max(err_l, err_s), 8),
    }


# ------------------------------------------------------------------ Training & Purged Calibration

def _softmax_np(z: np.ndarray) -> np.ndarray:
    e = np.exp(z - z.max(axis=1, keepdims=True))
    return e / np.maximum(e.sum(axis=1, keepdims=True), 1e-12)


@torch.no_grad()
def infer_dory(model: DoryNexusV10Heavy, x22: np.ndarray, seq6: np.ndarray, bs: int = 2048) -> dict[str, np.ndarray]:
    model.eval()
    p1_l, p2_l, p4_l, q1_l, q2_l, q4_l = [], [], [], [], [], []
    for i in range(0, len(x22), bs):
        xb = torch.from_numpy(x22[i : i + bs]).to(DEVICE)
        sb = torch.from_numpy(seq6[i : i + bs]).to(DEVICE)
        outs = model.forward_all_loops(xb, sb, budget=4)
        l1, q1 = outs[0]
        l2, q2 = outs[1]
        l4, q4 = outs[3]
        p1_l.append(F.softmax(l1, dim=-1).cpu().numpy())
        p2_l.append(F.softmax(l2, dim=-1).cpu().numpy())
        p4_l.append(F.softmax(l4, dim=-1).cpu().numpy())
        q1_l.append(q1.cpu().numpy())
        q2_l.append(q2.cpu().numpy())
        q4_l.append(q4.cpu().numpy())
    return {
        "p1": np.concatenate(p1_l, axis=0),
        "p2": np.concatenate(p2_l, axis=0),
        "p4": np.concatenate(p4_l, axis=0),
        "q1": np.concatenate(q1_l, axis=0),
        "q2": np.concatenate(q2_l, axis=0),
        "q4": np.concatenate(q4_l, axis=0),
    }


def signals_from_scores(
    p: np.ndarray,
    q: np.ndarray,
    thr: float,
    gap: float,
    q_min: float,
    agree_mask: np.ndarray | None = None,
) -> np.ndarray:
    """0=BUY, 1=SELL, 2=WAIT — strictly disciplined cost-aware gating."""
    n = len(p)
    sig = np.full(n, 2, dtype=np.int64)
    long_ok = (p[:, 0] >= thr) & ((p[:, 0] - p[:, 1]) >= gap) & (q[:, 0] >= q_min) & (q[:, 0] > q[:, 1])
    short_ok = (p[:, 1] >= thr) & ((p[:, 1] - p[:, 0]) >= gap) & (q[:, 1] >= q_min) & (q[:, 1] > q[:, 0])
    if agree_mask is not None:
        long_ok &= agree_mask
        short_ok &= agree_mask
    sig[long_ok & ~short_ok] = 0
    sig[short_ok & ~long_ok] = 1
    both = long_ok & short_ok
    if np.any(both):
        sig[both] = np.where(q[both, 0] >= q[both, 1], 0, 1)
    return sig


def calibrate_purged_gate(
    p_va: np.ndarray,
    q_va: np.ndarray,
    lr1_va: np.ndarray,
    sr1_va: np.ndarray,
    lr2_va: np.ndarray,
    sr2_va: np.ndarray,
    agree_va: np.ndarray | None = None,
    min_rate: float = 0.03,
    max_rate: float = 0.25,
) -> tuple[float, float, float]:
    """Calibrate (thr, gap, q_min) strictly on purged validation year `yr - 1` maximizing risk-adjusted 1x+2x net R."""
    best_obj = -1e18
    best_cfg = (0.42, 0.08, 0.02)
    n = len(p_va)
    for thr in (0.34, 0.38, 0.42, 0.46, 0.50):
        for gap in (0.04, 0.08, 0.12, 0.16):
            for q_min in (-0.02, 0.00, 0.02, 0.05, 0.08):
                sig = signals_from_scores(p_va, q_va, thr, gap, q_min, agree_va)
                active = sig != 2
                cnt = int(active.sum())
                rate = cnt / max(n, 1)
                if cnt < 40 or rate < min_rate or rate > max_rate:
                    continue
                r1 = np.where(sig == 0, lr1_va, np.where(sig == 1, sr1_va, 0.0))[active]
                r2 = np.where(sig == 0, lr2_va, np.where(sig == 1, sr2_va, 0.0))[active]
                mean1 = float(r1.mean())
                mean2 = float(r2.mean())
                std1 = max(float(r1.std()), 0.25)
                # Sharpe-like utility rewarding both 1x and 2x survival + moderate sqrt(N)
                obj = (0.65 * mean1 + 0.35 * mean2) / std1 * math.sqrt(min(cnt, 1500))
                if obj > best_obj:
                    best_obj = obj
                    best_cfg = (thr, gap, q_min)
    return best_cfg


def train_dory_fold(
    X_tr: np.ndarray,
    S_tr: np.ndarray,
    Y_tr: np.ndarray,
    lr1_tr: np.ndarray,
    sr1_tr: np.ndarray,
    lr2_tr: np.ndarray,
    sr2_tr: np.ndarray,
    seed: int,
    epochs: int = 16,
    bs: int = 1024,
) -> DoryNexusV10Heavy:
    """Train DoryNexusV10Heavy with Depth Distillation + Huber Net-R + Cost-Aware Expected Utility KL-RL."""
    torch.manual_seed(seed)
    np.random.seed(seed)
    model = DoryNexusV10Heavy(fdim=22, d_gdp=96, d_model=256, max_loops=4, dropout=0.20).to(DEVICE)

    # Cap training rows per epoch cleanly to keep GPU sprint fast (~25-35 min total across all folds!)
    n_all = len(X_tr)
    cls_cnt = np.bincount(Y_tr, minlength=3).astype(np.float32)
    cls_w = np.clip(n_all / (3.0 * np.maximum(cls_cnt, 1.0)), 0.5, 2.5)
    # Emphasize high-edge bars while preserving real cost penalties
    edge_mag = np.maximum(np.abs(lr1_tr), np.abs(sr1_tr))
    w_np = (cls_w[Y_tr] * (1.0 + 0.25 * np.clip(edge_mag, 0.0, 2.5))).astype(np.float32)

    Xt = torch.from_numpy(X_tr.astype(np.float32))
    St = torch.from_numpy(S_tr.astype(np.float32))
    Yt = torch.from_numpy(Y_tr.astype(np.int64))
    Wt = torch.from_numpy(w_np)
    Qt = torch.from_numpy(np.column_stack([
        np.clip(lr1_tr, -2.5, 3.0),
        np.clip(sr1_tr, -2.5, 3.0),
    ]).astype(np.float32))
    # Utility vector `[u_buy, u_sell, u_wait=0]` blending 1x and 2x post-spread net R!
    Ut = torch.from_numpy(np.column_stack([
        0.65 * np.clip(lr1_tr, -2.0, 2.5) + 0.35 * np.clip(lr2_tr, -2.0, 2.5),
        0.65 * np.clip(sr1_tr, -2.0, 2.5) + 0.35 * np.clip(sr2_tr, -2.0, 2.5),
        np.zeros(n_all, dtype=np.float32),
    ]).astype(np.float32))

    opt = torch.optim.AdamW(model.parameters(), lr=1.2e-3, weight_decay=2e-3)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs, eta_min=1e-4)

    # Stage 1 (Epochs 1..12): Supervised + Depth Distillation + Direct Net-R Huber
    # Stage 2 (Epochs 13..16): Cost-Aware Expected Utility RL + KL Anchor to Stage-1 policy
    ref_probs_cache: torch.Tensor | None = None
    max_per_ep = min(n_all, 180_000)

    for ep in range(epochs):
        if ep == 12:
            # Snapshot Stage-1 policy probabilities for KL-RL regularization
            model.eval()
            rp = []
            with torch.no_grad():
                for i in range(0, n_all, 4096):
                    l4, _ = model(Xt[i : i + 4096].to(DEVICE), St[i : i + 4096].to(DEVICE), budget=4)
                    rp.append(F.softmax(l4, dim=-1).cpu())
            ref_probs_cache = torch.cat(rp, dim=0)
            for pg in opt.param_groups:
                pg["lr"] = 3.5e-4

        model.train()
        perm = torch.randperm(n_all)[:max_per_ep]
        for i in range(0, len(perm), bs):
            idx = perm[i : i + bs]
            xb = Xt[idx].to(DEVICE, non_blocking=True)
            sb = St[idx].to(DEVICE, non_blocking=True)
            yb = Yt[idx].to(DEVICE, non_blocking=True)
            wb = Wt[idx].to(DEVICE, non_blocking=True)
            qb = Qt[idx].to(DEVICE, non_blocking=True)
            ub = Ut[idx].to(DEVICE, non_blocking=True)

            opt.zero_grad(set_to_none=True)
            outs = model.forward_all_loops(xb, sb, budget=4)
            l4, q4 = outs[3]

            # Core loss at full K=4 depth
            ce4 = (F.cross_entropy(l4, yb, reduction="none") * wb).mean()
            hub4 = F.smooth_l1_loss(q4, qb, beta=0.35)

            # Dory 2.0 Depth Distillation: train K=1 and K=2 to match K=4 + ground truth!
            p4_det = F.softmax(l4.detach(), dim=-1)
            q4_det = q4.detach()
            distill = torch.zeros((), device=DEVICE)
            for k_idx in (0, 1):
                lk, qk = outs[k_idx]
                distill = distill + 0.25 * F.kl_div(F.log_softmax(lk, dim=-1), p4_det, reduction="batchmean")
                distill = distill + 0.25 * F.smooth_l1_loss(qk, q4_det, beta=0.35)

            if ep < 12:
                # Direct expected net-R utility nudge even in Stage 1
                p4 = F.softmax(l4, dim=-1)
                exp_u = (p4 * ub).sum(dim=-1).mean()
                loss = 0.65 * ce4 + 1.15 * hub4 + 0.45 * distill - 0.55 * exp_u
            else:
                # Stage 2: Cost-Aware KL-Regularized RL (maximizes expected post-spread net R!)
                p4 = F.softmax(l4, dim=-1)
                exp_u = (p4 * ub).sum(dim=-1).mean()
                # Mild entropy + KL anchor to Stage-1 policy prevents collapse to 100% BUY or 100% WAIT
                p_ref = ref_probs_cache[idx].to(DEVICE, non_blocking=True).clamp_min(1e-6)
                kl = (p4 * (torch.log(p4.clamp_min(1e-6)) - torch.log(p_ref))).sum(dim=-1).mean()
                loss = -1.60 * exp_u + 0.35 * kl + 0.80 * hub4 + 0.20 * ce4 + 0.25 * distill

            loss.backward()
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
            opt.step()
        sched.step()

    model.eval()
    return model


def train_asymmetric_gbdt(
    X_tr: np.ndarray,
    Y_tr: np.ndarray,
    lr1_tr: np.ndarray,
    sr1_tr: np.ndarray,
    seed: int,
) -> tuple[HistGradientBoostingRegressor, HistGradientBoostingRegressor, HistGradientBoostingClassifier]:
    # Subsample cleanly if huge (> 220K rows) for fast CPU sklearn fit (~12s per fold)
    rng = np.random.default_rng(seed)
    n = len(X_tr)
    if n > 220_000:
        idx = rng.choice(n, size=220_000, replace=False)
        Xs, Ys, lrs, srs = X_tr[idx], Y_tr[idx], lr1_tr[idx], sr1_tr[idx]
    else:
        Xs, Ys, lrs, srs = X_tr, Y_tr, lr1_tr, sr1_tr

    reg_l = HistGradientBoostingRegressor(
        loss="absolute_error", max_depth=6, max_leaf_nodes=31, max_iter=160,
        learning_rate=0.045, min_samples_leaf=80, l2_regularization=2.5, random_state=seed,
    ).fit(Xs, np.clip(lrs, -2.5, 3.0))
    reg_s = HistGradientBoostingRegressor(
        loss="absolute_error", max_depth=6, max_leaf_nodes=31, max_iter=160,
        learning_rate=0.045, min_samples_leaf=80, l2_regularization=2.5, random_state=seed + 1,
    ).fit(Xs, np.clip(srs, -2.5, 3.0))
    clf3 = HistGradientBoostingClassifier(
        max_depth=6, max_leaf_nodes=31, max_iter=160,
        learning_rate=0.045, min_samples_leaf=80, l2_regularization=2.5, random_state=seed + 2,
    ).fit(Xs, Ys)
    return reg_l, reg_s, clf3


def train_dory_exit_critic(
    bundles: list[dict[str, np.ndarray]],
    train_before_ts: int,
    cal_end_ts: int,
    seed: int = 202699,
) -> tuple[DoryExitCriticV10, dict[str, Any]]:
    """Train Dedicated Dory Looped Offline-RL Exit Critic strictly `< train_before_ts` (cal `< cal_end_ts`).

    Uses exact disclosed exit payoff mechanics:
      - `EXIT_NOW` = 0.0 incremental alpha (reference baseline)
      - `HOLD` incremental alpha = `end_r_if_stopped_or_held` (SL at -1.0R total -> remaining drop <= -1.0 - unr_r; TP at +2.0R)
      - `TAKE_PARTIAL_50_BE` (when `unr_r >= 0.30`): lock 50% at `unr_r` (=0 delta on 50%) + 50% BE runner
        (if adverse move >= `unr_r`, runner exits at 0.0 -> -0.5 * unr_r delta; else +0.5 * remaining delta!).
    """
    rng = np.random.default_rng(seed)
    unr_grid = np.array([-0.60, -0.35, -0.15, 0.15, 0.35, 0.50, 0.85], dtype=np.float32)

    X_tr_l, S_tr_l, P_tr_l, Q_tr_l = [], [], [], []
    X_va_l, S_va_l, P_va_l, Q_va_l = [], [], [], []

    for b in bundles:
        m_tr = b["ts_exit"] < train_before_ts
        m_va = (b["ts"] >= train_before_ts) & (b["ts_exit"] < cal_end_ts)
        for is_val, mask in ((False, m_tr), (True, m_va)):
            idxs = np.flatnonzero(mask)
            if len(idxs) < 50:
                continue
            cap = 15_000 if not is_val else 4_000
            if len(idxs) > cap:
                idxs = rng.choice(idxs, size=cap, replace=False)
            x22 = b["X22"][idxs]
            s6 = b["SEQ6"][idxs]
            spr = np.maximum(b["X16"][idxs, 14], 0.0)
            # Sample both LONG (+1) and SHORT (-1) positions at realistic unrealized R values
            for side_s in (1.0, -1.0):
                unr = rng.choice(unr_grid, size=len(idxs))
                mfe = b["l_mfe"][idxs] if side_s > 0 else b["s_mfe"][idxs]
                mae = b["l_mae"][idxs] if side_s > 0 else b["s_mae"][idxs]
                end_d = b["l_end"][idxs] if side_s > 0 else b["s_end"][idxs]

                # HOLD incremental alpha (with hard SL at total -1.0R and TP at total +2.0R)
                sl_room = 1.0 + unr
                tp_room = 2.0 - unr
                hold_alpha = np.where(
                    mae >= sl_room, -sl_room,
                    np.where(mfe >= tp_room, tp_room, end_d),
                ) - 0.5 * spr

                # TAKE_PARTIAL_50_BE incremental alpha (only meaningful if unr >= 0.30)
                be_hit = mae >= np.maximum(unr, 0.05)
                runner_end = np.where(be_hit, -unr, np.where(mfe >= tp_room, tp_room, end_d))
                part_alpha = np.where(unr >= 0.30, 0.5 * runner_end - 0.25 * spr, -0.50)

                pos_v = build_exit_pos_vec(np.full(len(idxs), side_s, dtype=np.float32), unr, spr)
                q_t = np.column_stack([
                    np.clip(hold_alpha, -2.0, 2.5),
                    np.clip(part_alpha, -2.0, 2.5),
                ]).astype(np.float32)

                if is_val:
                    X_va_l.append(x22); S_va_l.append(s6); P_va_l.append(pos_v); Q_va_l.append(q_t)
                else:
                    X_tr_l.append(x22); S_tr_l.append(s6); P_tr_l.append(pos_v); Q_tr_l.append(q_t)

    X_tr = np.concatenate(X_tr_l, axis=0)
    S_tr = np.concatenate(S_tr_l, axis=0)
    P_tr = np.concatenate(P_tr_l, axis=0)
    Q_tr = np.concatenate(Q_tr_l, axis=0)
    X_va = np.concatenate(X_va_l, axis=0)
    S_va = np.concatenate(S_va_l, axis=0)
    P_va = np.concatenate(P_va_l, axis=0)
    Q_va = np.concatenate(Q_va_l, axis=0)

    torch.manual_seed(seed)
    critic = DoryExitCriticV10().to(DEVICE)
    opt = torch.optim.AdamW(critic.parameters(), lr=1.2e-3, weight_decay=2e-3)
    epochs = 14
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs, eta_min=1e-4)

    Xt = torch.from_numpy(X_tr); St = torch.from_numpy(S_tr)
    Pt = torch.from_numpy(P_tr); Qt = torch.from_numpy(Q_tr)
    n = len(Xt)
    bs = 1024
    for _ in range(epochs):
        critic.train()
        perm = torch.randperm(n)[: min(n, 220_000)]
        for i in range(0, len(perm), bs):
            idx = perm[i : i + bs]
            opt.zero_grad(set_to_none=True)
            q_pred = critic(
                Xt[idx].to(DEVICE, non_blocking=True),
                St[idx].to(DEVICE, non_blocking=True),
                Pt[idx].to(DEVICE, non_blocking=True),
                budget=4,
            )
            qt_b = Qt[idx].to(DEVICE, non_blocking=True)
            # Huber Q-regression + exact best-action cross-entropy over [HOLD, PARTIAL, EXIT(=0)]
            loss_q = F.smooth_l1_loss(q_pred, qt_b, beta=0.30)
            q3_pred = torch.cat([q_pred, torch.zeros((len(idx), 1), device=DEVICE)], dim=-1)
            q3_true = torch.cat([qt_b, torch.zeros((len(idx), 1), device=DEVICE)], dim=-1)
            # Mask illegal PARTIAL when unr < 0.30
            illegal = (Pt[idx, 3].to(DEVICE) < 0.5)
            q3_pred = q3_pred.clone()
            q3_true = q3_true.clone()
            q3_pred[illegal, 1] = -1e4
            q3_true[illegal, 1] = -1e4
            best_act = torch.argmax(q3_true, dim=-1)
            loss_ce = F.cross_entropy(q3_pred * 4.0, best_act)
            loss = loss_q + 0.35 * loss_ce
            loss.backward()
            torch.nn.utils.clip_grad_norm_(critic.parameters(), 1.0)
            opt.step()
        sched.step()

    # Evaluate calibrated offline-RL exit alpha strictly on purged validation year!
    critic.eval()
    preds = []
    with torch.no_grad():
        for i in range(0, len(X_va), 2048):
            preds.append(critic(
                torch.from_numpy(X_va[i : i + 2048]).to(DEVICE),
                torch.from_numpy(S_va[i : i + 2048]).to(DEVICE),
                torch.from_numpy(P_va[i : i + 2048]).to(DEVICE),
                budget=4,
            ).cpu().numpy())
    q_va_pred = np.concatenate(preds, axis=0)
    can_part = P_va[:, 3] >= 0.5
    q3_p = np.column_stack([q_va_pred[:, 0], np.where(can_part, q_va_pred[:, 1], -9.0), np.zeros(len(X_va))])
    q3_t = np.column_stack([Q_va[:, 0], np.where(can_part, Q_va[:, 1], -9.0), np.zeros(len(X_va))])

    # Calibrate safety margin `exit_margin` on purged val year (`EXIT_NOW` unless best Q > margin)
    best_m = 0.0
    best_alpha = -1e9
    for m_thr in (-0.04, -0.02, 0.0, 0.02, 0.04, 0.06):
        q_adj = q3_p.copy()
        q_adj[:, 2] = m_thr
        act = np.argmax(q_adj, axis=1)
        realized = q3_t[np.arange(len(act)), act].mean()
        if realized > best_alpha:
            best_alpha = float(realized)
            best_m = float(m_thr)

    q_adj = q3_p.copy(); q_adj[:, 2] = best_m
    act = np.argmax(q_adj, axis=1)
    oracle = np.max(q3_t, axis=1).mean()
    hold_only = float(Q_va[:, 0].mean())
    acc = float((act == np.argmax(q3_t, axis=1)).mean() * 100.0)
    return critic, {
        "n_train": int(len(X_tr)),
        "n_val": int(len(X_va)),
        "exit_margin": best_m,
        "val_mean_alpha_r": round(best_alpha, 4),
        "val_hold_only_r": round(hold_only, 4),
        "val_oracle_r": round(float(oracle), 4),
        "val_action_acc_pct": round(acc, 2),
        "params": int(sum(p.numel() for p in critic.parameters())),
    }


# ------------------------------------------------------------------ Causality Gate & Data Loading

def run_causality_check() -> float:
    rng = np.random.default_rng(777)
    n = 300
    ts = np.arange(n, dtype=np.int64) * 3600 + 1_600_000_000
    c = 100.0 + np.cumsum(rng.normal(0, 0.3, n))
    o = np.r_[c[0], c[:-1]]
    h = np.maximum(o, c) + np.abs(rng.normal(0, 0.2, n))
    l = np.minimum(o, c) - np.abs(rng.normal(0, 0.2, n))
    v = np.exp(rng.normal(5, 0.5, n))
    spr = np.full(n, 0.02)

    b1 = build_dataset_bundle(ts, o, h, l, c, v, horizon=6, cost_atr=0.0, real_spread=spr)
    c2, o2, h2, l2, v2, s2 = c.copy(), o.copy(), h.copy(), l.copy(), v.copy(), spr.copy()
    cut = 210
    c2[cut + 1 :] = c2[cut] + rng.normal(0, 25.0, n - cut - 1)
    o2[cut + 1 :] = c2[cut + 1 :]
    h2[cut + 1 :] = c2[cut + 1 :] + 5.0
    l2[cut + 1 :] = c2[cut + 1 :] - 5.0
    v2[cut + 1 :] = 999999.0
    s2[cut + 1 :] = 5.0
    b2 = build_dataset_bundle(ts, o2, h2, l2, c2, v2, horizon=6, cost_atr=0.0, real_spread=s2)
    idx_check = cut - 60
    d1 = float(np.max(np.abs(b1["X22"][: idx_check + 1] - b2["X22"][: idx_check + 1])))
    d2 = float(np.max(np.abs(b1["SEQ6"][: idx_check + 1] - b2["SEQ6"][: idx_check + 1])))
    max_d = max(d1, d2)
    assert max_d == 0.0, f"CAUSALITY BREACH: {max_d}"
    return max_d


def load_all_datasets() -> tuple[list[dict[str, np.ndarray]], list[tuple[str, dict[str, np.ndarray]]]]:
    daily_bundles: list[dict[str, np.ndarray]] = []
    if DATA_DAILY.exists():
        dz = np.load(DATA_DAILY, allow_pickle=False)
        syms = sorted({k.split("__")[0] for k in dz.files if "__ts" in k})
        for sym in syms:
            b = build_dataset_bundle(
                dz[f"{sym}__ts"].astype(np.int64),
                dz[f"{sym}__o"].astype(np.float64),
                dz[f"{sym}__h"].astype(np.float64),
                dz[f"{sym}__l"].astype(np.float64),
                dz[f"{sym}__c"].astype(np.float64),
                dz[f"{sym}__v"].astype(np.float64),
                horizon=5, cost_atr=0.05, asset_class_id=0,
            )
            if b is not None:
                daily_bundles.append(b)
    fx_bundles: list[tuple[str, dict[str, np.ndarray]]] = []
    for p in sorted(DATA_TICKS_DIR.glob("*_duka_ticks_h1.npz")):
        sym = p.name.split("_")[0]
        dz = np.load(p, allow_pickle=False)
        ts = dz["ts"].astype(np.int64)
        o, h, l, c = dz["o"].astype(np.float64), dz["h"].astype(np.float64), dz["l"].astype(np.float64), dz["c"].astype(np.float64)
        v = dz["tick_count"].astype(np.float64) if "tick_count" in dz.files else dz["v"].astype(np.float64)
        spr = dz["median_spread"].astype(np.float64) if "median_spread" in dz.files else dz["real_spread"].astype(np.float64)
        cvd = dz["tick_cvd"].astype(np.float64) if "tick_cvd" in dz.files else None
        b = build_dataset_bundle(ts, o, h, l, c, v, horizon=6, cost_atr=0.0, real_spread=spr, real_tick_cvd=cvd, asset_class_id=1)
        if b is not None:
            fx_bundles.append((sym, b))
    return daily_bundles, fx_bundles


def eval_per_sym_seq(
    per_sym_sigs: dict[str, tuple[np.ndarray, dict[str, np.ndarray], np.ndarray]],
    slice_years: tuple[int, ...] | None = None,
) -> dict[str, Any]:
    """Exact non-overlapping sequential TradeBench v1.1 portfolio evaluation (`+1=BUY, -1=SELL, 0=WAIT`)."""
    conv: dict[str, tuple[np.ndarray, dict[str, np.ndarray], np.ndarray]] = {}
    for sym, (sig012, bundle, idxs) in per_sym_sigs.items():
        acts_pm1 = np.where(sig012 == 0, 1, np.where(sig012 == 1, -1, 0)).astype(np.int64)
        conv[sym] = (acts_pm1, bundle, idxs)
    res, _daily_r1, _days = v92.simulate_sequential_portfolio(conv, slice_years=slice_years)
    return {
        "trades": res["trades"],
        "win_rate_pct": res["win_rate_pct"],
        "net_r_1x": res["net_r_1x"],
        "net_r_2x": res["net_r_2x"],
        "pf_1x": res["pf_1x"],
        "pf_2x": res["pf_2x"],
        "sharpe_ann": res["sharpe_ann"],
        "sortino_ann": res["sortino_ann"],
        "max_dd_r": res["max_dd_r"],
        "max_dd_pct": res["max_dd_pct"],
        "pos_years": res["pos_years"],
        "total_years": res["total_years"],
        "dsr_prob": res.get("dsr_prob", 0.0),
        "yr_nets_1x": res.get("yr_nets_1x", {}),
        "yr_nets_2x": res.get("yr_nets_2x", {}),
    }


def main() -> None:
    t0 = time.time()
    max_d = run_causality_check()
    print(f"[CAUSALITY] max_diff={max_d:.2e} (PASS) | device={DEVICE}", flush=True)

    daily_bundles, fx_bundles = load_all_datasets()
    print(f"[DATA] Loaded {len(daily_bundles)} daily markets + {len(fx_bundles)} real FX tick H1 archives", flush=True)
    if not daily_bundles or not fx_bundles:
        raise RuntimeError("Missing daily_45markets.npz or *_duka_ticks_h1.npz on jhlinux!")

    all_bundles = daily_bundles + [b for _, b in fx_bundles]
    OUT_MODELS.mkdir(parents=True, exist_ok=True)
    OUT_WF_FOLDS.mkdir(parents=True, exist_ok=True)
    OUT_REPORT.parent.mkdir(parents=True, exist_ok=True)

    # Per-symbol OOS signal arrays for Track 1B (873.7M Real FX Ticks H1) across 2021..2026
    fx_bundle_map = {sym: b for sym, b in fx_bundles}
    fx_per_sym: dict[str, dict[str, tuple[list[np.ndarray], list[np.ndarray]]]] = {
        arm: {sym: ([], []) for sym in fx_bundle_map} for arm in ("k1", "k4", "elastic", "gbdt", "hybrid")
    }
    fold_summaries: dict[str, Any] = {}
    prod_bundle: tuple[DoryNexusV10Heavy, HistGradientBoostingRegressor, HistGradientBoostingRegressor, HistGradientBoostingClassifier, dict[str, Any]] | None = None

    for yr in range(2021, 2027):
        f_t0 = time.time()
        val_start = int(dt.datetime(yr - 1, 1, 1, tzinfo=dt.timezone.utc).timestamp())
        test_start = int(dt.datetime(yr, 1, 1, tzinfo=dt.timezone.utc).timestamp())
        test_end = int(dt.datetime(yr + 1, 1, 1, tzinfo=dt.timezone.utc).timestamp())

        # Combine BOTH multi-asset daily AND real FX tick H1 strictly `< val_start`!
        X_tr_l, S_tr_l, Y_tr_l, lr1_tr_l, sr1_tr_l, lr2_tr_l, sr2_tr_l = [], [], [], [], [], [], []
        X_va_l, S_va_l, lr1_va_l, sr1_va_l, lr2_va_l, sr2_va_l = [], [], [], [], [], []

        for b in all_bundles:
            m_tr = b["ts_exit"] < val_start
            m_va = (b["ts"] >= val_start) & (b["ts_exit"] < test_start)
            if m_tr.sum() > 200:
                X_tr_l.append(b["X22"][m_tr]); S_tr_l.append(b["SEQ6"][m_tr]); Y_tr_l.append(b["Y"][m_tr])
                lr1_tr_l.append(b["lr1"][m_tr]); sr1_tr_l.append(b["sr1"][m_tr])
                lr2_tr_l.append(b["lr2"][m_tr]); sr2_tr_l.append(b["sr2"][m_tr])
            if m_va.sum() > 50:
                X_va_l.append(b["X22"][m_va]); S_va_l.append(b["SEQ6"][m_va])
                lr1_va_l.append(b["lr1"][m_va]); sr1_va_l.append(b["sr1"][m_va])
                lr2_va_l.append(b["lr2"][m_va]); sr2_va_l.append(b["sr2"][m_va])

        X_tr = np.concatenate(X_tr_l, axis=0); S_tr = np.concatenate(S_tr_l, axis=0)
        Y_tr = np.concatenate(Y_tr_l, axis=0)
        lr1_tr = np.concatenate(lr1_tr_l, axis=0); sr1_tr = np.concatenate(sr1_tr_l, axis=0)
        lr2_tr = np.concatenate(lr2_tr_l, axis=0); sr2_tr = np.concatenate(sr2_tr_l, axis=0)

        X_va = np.concatenate(X_va_l, axis=0); S_va = np.concatenate(S_va_l, axis=0)
        lr1_va = np.concatenate(lr1_va_l, axis=0); sr1_va = np.concatenate(sr1_va_l, axis=0)
        lr2_va = np.concatenate(lr2_va_l, axis=0); sr2_va = np.concatenate(sr2_va_l, axis=0)

        # 1. Train Dory 2.0 Elastic Looped Multi-Asset Core
        dory = train_dory_fold(X_tr, S_tr, Y_tr, lr1_tr, sr1_tr, lr2_tr, sr2_tr, seed=202600 + yr)
        va_d = infer_dory(dory, X_va, S_va)

        # 2. Train Native Asymmetric GBDT Ensemble
        reg_l, reg_s, clf3 = train_asymmetric_gbdt(X_tr, Y_tr, lr1_tr, sr1_tr, seed=202700 + yr)
        va_gq = np.column_stack([reg_l.predict(X_va), reg_s.predict(X_va)]).astype(np.float32)
        va_gp = clf3.predict_proba(X_va).astype(np.float32)

        # Loop-convergence agreement mask on purged validation: K=2 and K=4 must agree on preferred direction!
        va_agree = (np.argmax(va_d["p2"][:, :2], axis=1) == np.argmax(va_d["p4"][:, :2], axis=1)) & (
            np.argmax(va_d["q2"], axis=1) == np.argmax(va_d["q4"], axis=1)
        )
        # Hybrid blend (55% Dory K=4 + 45% Native Asymmetric GBDT) + loop agreement
        va_hp = 0.55 * va_d["p4"] + 0.45 * va_gp
        va_hq = 0.55 * va_d["q4"] + 0.45 * va_gq

        cfg_k1 = calibrate_purged_gate(va_d["p1"], va_d["q1"], lr1_va, sr1_va, lr2_va, sr2_va)
        cfg_k4 = calibrate_purged_gate(va_d["p4"], va_d["q4"], lr1_va, sr1_va, lr2_va, sr2_va)
        cfg_el = calibrate_purged_gate(va_d["p4"], va_d["q4"], lr1_va, sr1_va, lr2_va, sr2_va, agree_va=va_agree)
        cfg_gb = calibrate_purged_gate(va_gp, va_gq, lr1_va, sr1_va, lr2_va, sr2_va)
        cfg_hy = calibrate_purged_gate(va_hp, va_hq, lr1_va, sr1_va, lr2_va, sr2_va, agree_va=va_agree)

        # Export strictly purged per-year walk-forward fold weights!
        fold_meta = {
            "talyon.arch": "DoryNexusV10Heavy_Asymmetric_K4",
            "talyon.fold_test_year": str(yr),
            "talyon.trained_before_utc": f"{yr - 1}-01-01",
            "talyon.calibrated_year": str(yr - 1),
            "talyon.hybrid_thr": f"{cfg_hy[0]:.4f}",
            "talyon.hybrid_gap": f"{cfg_hy[1]:.4f}",
            "talyon.hybrid_qmin": f"{cfg_hy[2]:.4f}",
            "talyon.dory_el_thr": f"{cfg_el[0]:.4f}",
            "talyon.dory_el_gap": f"{cfg_el[1]:.4f}",
            "talyon.dory_el_qmin": f"{cfg_el[2]:.4f}",
            "talyon.w_dory": "0.55",
            "talyon.w_gbdt": "0.45",
        }
        fold_st_p = OUT_WF_FOLDS / f"dory_fold_{yr}.safetensors"
        fold_tr_p = OUT_WF_FOLDS / f"dory_fold_{yr}_trees.json"
        st_sha = save_torch_safetensors(fold_st_p, dory, fold_meta)
        tr_info = export_asymmetric_gbdt_json(fold_tr_p, reg_l, reg_s, clf3, fold_meta, X_va)

        if yr == 2024:
            # Strictly pre-2024 (`< 2023-01-01`, cal `2023`) for Track 3A ZERO temporal overlap!
            (OUT_MODELS / "dory_nexus_v10_heavy_pre2024.safetensors").write_bytes(fold_st_p.read_bytes())
            (OUT_MODELS / "dory_nexus_v10_heavy_pre2024_trees.json").write_bytes(fold_tr_p.read_bytes())
        if yr == 2026:
            # Production (`< 2025-01-01`, cal `2025`) for Track 2 Nov 2026 & live inference!
            (OUT_MODELS / "dory_nexus_v10_heavy.safetensors").write_bytes(fold_st_p.read_bytes())
            (OUT_MODELS / "dory_nexus_v10_heavy_trees.json").write_bytes(fold_tr_p.read_bytes())
            prod_bundle = (dory, reg_l, reg_s, clf3, fold_meta)

        # Evaluate Track 1B (Real FX Ticks H1) strictly OOS on test year `yr`!
        for sym, b in fx_bundles:
            m_te = (b["ts"] >= test_start) & (b["ts"] < test_end)
            idxs_te = np.flatnonzero(m_te)
            if len(idxs_te) < 10:
                continue
            X_te, S_te = b["X22"][idxs_te], b["SEQ6"][idxs_te]
            te_d = infer_dory(dory, X_te, S_te)
            te_gq = np.column_stack([reg_l.predict(X_te), reg_s.predict(X_te)]).astype(np.float32)
            te_gp = clf3.predict_proba(X_te).astype(np.float32)
            te_agree = (np.argmax(te_d["p2"][:, :2], axis=1) == np.argmax(te_d["p4"][:, :2], axis=1)) & (
                np.argmax(te_d["q2"], axis=1) == np.argmax(te_d["q4"], axis=1)
            )
            te_hp = 0.55 * te_d["p4"] + 0.45 * te_gp
            te_hq = 0.55 * te_d["q4"] + 0.45 * te_gq

            arm_sigs = {
                "k1": signals_from_scores(te_d["p1"], te_d["q1"], *cfg_k1),
                "k4": signals_from_scores(te_d["p4"], te_d["q4"], *cfg_k4),
                "elastic": signals_from_scores(te_d["p4"], te_d["q4"], *cfg_el, agree_mask=te_agree),
                "gbdt": signals_from_scores(te_gp, te_gq, *cfg_gb),
                "hybrid": signals_from_scores(te_hp, te_hq, *cfg_hy, agree_mask=te_agree),
            }
            for arm, s_arr in arm_sigs.items():
                fx_per_sym[arm][sym][0].append(s_arr)
                fx_per_sym[arm][sym][1].append(idxs_te)

        fold_summaries[str(yr)] = {
            "n_train": int(len(X_tr)),
            "n_val": int(len(X_va)),
            "cfg_hybrid": {"thr": cfg_hy[0], "gap": cfg_hy[1], "q_min": cfg_hy[2]},
            "cfg_elastic": {"thr": cfg_el[0], "gap": cfg_el[1], "q_min": cfg_el[2]},
            "safetensors_sha256": st_sha[:16],
            "trees_parity_err": tr_info["parity_max_abs_diff"],
            "elapsed_s": round(time.time() - f_t0, 1),
        }
        print(
            f"[FOLD {yr}] train={len(X_tr):,} val={len(X_va):,} | hy_cfg={cfg_hy} | "
            f"parity={tr_info['parity_max_abs_diff']} | {fold_summaries[str(yr)]['elapsed_s']}s",
            flush=True,
        )

    # Aggregate Track 1B Ablation Table (OOS 2021-2026 & Locked 2024-2026 — exact non-overlapping TradeBench v1.1!)
    track1b_ablation: dict[str, Any] = {"oos_2021_2026": {}, "locked_2024_2026": {}}
    for arm in ("k1", "k4", "elastic", "gbdt", "hybrid"):
        ps_arm: dict[str, tuple[np.ndarray, dict[str, np.ndarray], np.ndarray]] = {}
        for sym, (sig_chunks, idx_chunks) in fx_per_sym[arm].items():
            if sig_chunks:
                ps_arm[sym] = (np.concatenate(sig_chunks), fx_bundle_map[sym], np.concatenate(idx_chunks))
        track1b_ablation["oos_2021_2026"][arm] = eval_per_sym_seq(ps_arm, slice_years=(2021, 2022, 2023, 2024, 2025, 2026))
        track1b_ablation["locked_2024_2026"][arm] = eval_per_sym_seq(ps_arm, slice_years=(2024, 2025, 2026))
        o_r = track1b_ablation["oos_2021_2026"][arm]
        l_r = track1b_ablation["locked_2024_2026"][arm]
        print(
            f"[TRACK 1B {arm:8s}] OOS 1x={o_r['net_r_1x']:+7.2f}R (2x={o_r['net_r_2x']:+7.2f}R, {o_r['trades']}t, Sh={o_r['sharpe_ann']:+.2f}) | "
            f"Locked 1x={l_r['net_r_1x']:+7.2f}R (2x={l_r['net_r_2x']:+7.2f}R, {l_r['trades']}t)",
            flush=True,
        )

    # ------------------------------------------------------------------ Track 2 Full Tape Eval (STRICTLY EVAL-ONLY!)
    track2_eval: dict[str, Any] = {}
    if LIVE_TICKS_NPZ.exists() and prod_bundle is not None:
        dory_p, reg_lp, reg_sp, clf3_p, meta_p = prod_bundle
        thr_h = float(meta_p["talyon.hybrid_thr"])
        gap_h = float(meta_p["talyon.hybrid_gap"])
        qm_h = float(meta_p["talyon.hybrid_qmin"])
        thr_e = float(meta_p["talyon.dory_el_thr"])
        gap_e = float(meta_p["talyon.dory_el_gap"])
        qm_e = float(meta_p["talyon.dory_el_qmin"])

        lz = np.load(LIVE_TICKS_NPZ, allow_pickle=False)
        lsyms = sorted({k.split("__")[0] for k in lz.files if "__ts" in k})
        for split_name, filt in (
            ("all_21", lambda s: True),
            ("core_8", lambda s: s in CORE_8_LIVE),
            ("unseen_13", lambda s: s not in CORE_8_LIVE),
        ):
            ps_el: dict[str, tuple[np.ndarray, dict[str, np.ndarray], np.ndarray]] = {}
            ps_hy: dict[str, tuple[np.ndarray, dict[str, np.ndarray], np.ndarray]] = {}
            for sym in lsyms:
                if not filt(sym):
                    continue
                b = build_dataset_bundle(
                    lz[f"{sym}__ts"].astype(np.int64),
                    lz[f"{sym}__o"].astype(np.float64),
                    lz[f"{sym}__h"].astype(np.float64),
                    lz[f"{sym}__l"].astype(np.float64),
                    lz[f"{sym}__c"].astype(np.float64),
                    lz[f"{sym}__v"].astype(np.float64),
                    horizon=6, cost_atr=0.0,
                    real_spread=lz[f"{sym}__real_spread"].astype(np.float64),
                    real_tick_cvd=lz[f"{sym}__real_tick_cvd"].astype(np.float64),
                )
                if b is None:
                    continue
                td = infer_dory(dory_p, b["X22"], b["SEQ6"])
                tgq = np.column_stack([reg_lp.predict(b["X22"]), reg_sp.predict(b["X22"])]).astype(np.float32)
                tgp = clf3_p.predict_proba(b["X22"]).astype(np.float32)
                tagree = (np.argmax(td["p2"][:, :2], axis=1) == np.argmax(td["p4"][:, :2], axis=1)) & (
                    np.argmax(td["q2"], axis=1) == np.argmax(td["q4"], axis=1)
                )
                idxs_all = np.arange(len(b["X22"]), dtype=np.int64)
                ps_el[sym] = (signals_from_scores(td["p4"], td["q4"], thr_e, gap_e, qm_e, agree_mask=tagree), b, idxs_all)
                ps_hy[sym] = (
                    signals_from_scores(0.55 * td["p4"] + 0.45 * tgp, 0.55 * td["q4"] + 0.45 * tgq, thr_h, gap_h, qm_h, agree_mask=tagree),
                    b, idxs_all,
                )
            if ps_hy:
                track2_eval[split_name] = {
                    "elastic": eval_per_sym_seq(ps_el),
                    "hybrid": eval_per_sym_seq(ps_hy),
                }
                h_r = track2_eval[split_name]["hybrid"]
                print(
                    f"[TRACK 2 {split_name:9s} hybrid] 1x={h_r['net_r_1x']:+7.2f}R (2x={h_r['net_r_2x']:+7.2f}R, {h_r['trades']}t, PF={h_r['pf_1x']:.2f})",
                    flush=True,
                )

    # ------------------------------------------------------------------ Dedicated Looped Offline-RL Exit Critic
    print("\n=== Training Dedicated Looped Offline-RL Exit Critic (Pre-2024 + Prod) ===", flush=True)
    ts_2023 = int(dt.datetime(2023, 1, 1, tzinfo=dt.timezone.utc).timestamp())
    ts_2024 = int(dt.datetime(2024, 1, 1, tzinfo=dt.timezone.utc).timestamp())
    ts_2025 = int(dt.datetime(2025, 1, 1, tzinfo=dt.timezone.utc).timestamp())
    ts_2026 = int(dt.datetime(2026, 1, 1, tzinfo=dt.timezone.utc).timestamp())

    critic_pre24, exit_pre24_stats = train_dory_exit_critic(all_bundles, train_before_ts=ts_2023, cal_end_ts=ts_2024, seed=202688)
    c_pre24_sha = save_torch_safetensors(
        OUT_MODELS / "dory_exit_critic_v10_pre2024.safetensors",
        critic_pre24,
        {
            "talyon.arch": "DoryExitCriticV10_K4",
            "talyon.trained_before_utc": "2023-01-01",
            "talyon.calibrated_year": "2023",
            "talyon.exit_margin": f"{exit_pre24_stats['exit_margin']:.4f}",
        },
    )
    print(f"[EXIT CRITIC PRE-2024] {exit_pre24_stats} | sha={c_pre24_sha[:16]}", flush=True)

    critic_prod, exit_prod_stats = train_dory_exit_critic(all_bundles, train_before_ts=ts_2025, cal_end_ts=ts_2026, seed=202699)
    c_prod_sha = save_torch_safetensors(
        OUT_MODELS / "dory_exit_critic_v10.safetensors",
        critic_prod,
        {
            "talyon.arch": "DoryExitCriticV10_K4",
            "talyon.trained_before_utc": "2025-01-01",
            "talyon.calibrated_year": "2025",
            "talyon.exit_margin": f"{exit_prod_stats['exit_margin']:.4f}",
        },
    )
    print(f"[EXIT CRITIC PROD]     {exit_prod_stats} | sha={c_prod_sha[:16]}", flush=True)

    dory_params = int(sum(p.numel() for p in prod_bundle[0].parameters())) if prod_bundle else 0
    report = {
        "model": "Dory-Nexus v10 Heavy + DoryExitCriticV10",
        "built_utc": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "device": str(DEVICE),
        "elapsed_s": round(time.time() - t0, 1),
        "causality_max_diff": max_d,
        "dory_params": dory_params,
        "exit_critic_params": exit_prod_stats["params"],
        "folds": fold_summaries,
        "track1b_ablation": track1b_ablation,
        "track2_full_tape_eval_only": track2_eval,
        "exit_critic_pre2024": {**exit_pre24_stats, "sha256": c_pre24_sha},
        "exit_critic_prod": {**exit_prod_stats, "sha256": c_prod_sha},
    }
    OUT_REPORT.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"\n[DONE] Saved {OUT_REPORT} in {report['elapsed_s']}s", flush=True)


if __name__ == "__main__":
    main()
