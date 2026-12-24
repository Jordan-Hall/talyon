#!/usr/bin/env python3
"""From-scratch trainer for Talyon's pure-Rust Free-Crypto L2 HFT Scorer (`L2HftScorer`).

Trains on CSV feature streams dumped by:
  cargo run --release -p talyon-orderflow --example record_l2_features -- live_capture.jsonl l2_features.csv

Architecture (100% bit-exact with `crates/talyon-orderflow/src/hft_scorer.rs`):
  - Exact Bid/Ask Sign-Equivariant Streaming Dory 2.0 Gated DeltaProduct (n_heads=2, d_head=4, n_h=2)
  - DeepSeek 625-State Conditional Engram Memory (`engram_token` in 0..624, mirrored `624 - tok`)
  - Linear microstructure skip + Maker Adverse-Selection Toxicity Shield

Zero paid CME/COMEX data required: works directly on Talyon's free 3-venue crypto L2 feeds!
"""
from __future__ import annotations

import argparse
import csv
import json
from pathlib import Path

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

L2_FEATURES = 16
ENGRAM_STATES = 625
L2_SIGN_MASK = np.array([
    -1.0, -1.0, -1.0, -1.0, -1.0, 1.0, -1.0, -1.0,
    -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, 1.0,
], dtype=np.float32)


class L2GdpEngramNet(nn.Module):
    def __init__(self, gdp_heads: int = 2, gdp_d_head: int = 4):
        super().__init__()
        self.gdp_heads = gdp_heads
        self.gdp_d_head = gdp_d_head
        self.dim = gdp_heads * gdp_d_head
        self.lin = nn.Linear(L2_FEATURES, 3)
        self.in_proj = nn.Linear(L2_FEATURES, self.dim)
        self.g_proj = nn.Linear(self.dim, gdp_heads)
        nn.init.constant_(self.g_proj.bias, 1.6)
        self.k_projs = nn.ModuleList([nn.Linear(self.dim, self.dim, bias=False) for _ in range(2)])
        self.v_projs = nn.ModuleList([nn.Linear(self.dim, self.dim, bias=False) for _ in range(2)])
        self.b_projs = nn.ModuleList([nn.Linear(self.dim, gdp_heads) for _ in range(2)])
        self.q_proj = nn.Linear(self.dim, self.dim, bias=False)
        self.o_proj = nn.Linear(self.dim, self.dim, bias=False)
        self.gdp_out = nn.Linear(self.dim, 3, bias=False)
        self.engram = nn.Parameter(torch.zeros(ENGRAM_STATES, 3))
        self.engram_scale = 0.35

    def _run_branch(self, seq_x: torch.Tensor, tok_last: torch.Tensor) -> torch.Tensor:
        # seq_x: (B, W, 16)
        B, W, _ = seq_x.shape
        H, dh = self.gdp_heads, self.gdp_d_head
        S = seq_x.new_zeros(B * H, dh, dh)
        u_all = F.silu(self.in_proj(seq_x))
        g_all = torch.sigmoid(self.g_proj(u_all)).reshape(B, W, H)
        ks = [kp(u_all).reshape(B, W, H, dh) for kp in self.k_projs]
        vs = [vp(u_all).reshape(B, W, H, dh) for vp in self.v_projs]
        bs = [1.95 * torch.sigmoid(bp(u_all)).reshape(B, W, H) for bp in self.b_projs]
        for t in range(W):
            S = S * g_all[:, t].reshape(B * H, 1, 1)
            for br in range(2):
                k = ks[br][:, t].reshape(B * H, dh)
                v = vs[br][:, t].reshape(B * H, dh)
                beta = bs[br][:, t].reshape(B * H, 1)
                kn = k / k.norm(dim=-1, keepdim=True).clamp(min=1e-8)
                sk = torch.bmm(S, kn.unsqueeze(-1)).squeeze(-1)
                S = S + torch.bmm((beta * (v - sk)).unsqueeze(-1), kn.unsqueeze(-2))
        q = self.q_proj(u_all[:, -1]).reshape(B * H, dh)
        o = self.o_proj(u_all[:, -1]).reshape(B * H, dh)
        qn = q / q.norm(dim=-1, keepdim=True).clamp(min=1e-8)
        y = (F.silu(o) * torch.bmm(S, qn.unsqueeze(-1)).squeeze(-1)).reshape(B, self.dim)
        return self.lin(seq_x[:, -1]) + self.gdp_out(y) + self.engram_scale * self.engram[tok_last]

    def forward(self, seq_x: torch.Tensor, tok_last: torch.Tensor) -> torch.Tensor:
        sm = torch.from_numpy(L2_SIGN_MASK).to(seq_x.device)
        zp = self._run_branch(seq_x, tok_last)
        zn = self._run_branch(seq_x * sm, (ENGRAM_STATES - 1) - tok_last)
        zn_sw = torch.stack([zn[:, 1], zn[:, 0], zn[:, 2]], dim=-1)
        return 0.5 * (zp + zn_sw)

    def export_rust_json(self, mean: np.ndarray, std: np.ndarray) -> dict:
        r = lambda t: [round(float(v), 6) for v in t.detach().cpu().numpy().ravel()]
        return {
            "mean": [round(float(v), 6) for v in mean],
            "std": [round(float(v), 6) for v in std],
            "w_lin": r(self.lin.weight),
            "b_lin": r(self.lin.bias),
            "gdp_heads": self.gdp_heads,
            "gdp_d_head": self.gdp_d_head,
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
            "w_gdp_out": r(self.gdp_out.weight),
            "engram_logits": r(self.engram),
            "engram_scale": float(self.engram_scale),
            "max_maker_toxicity": 0.55,
            "min_dir_prob": 0.46,
            "min_dir_gap": 0.10,
        }


def load_csv(path: Path):
    ms, mids, toks, feats = [], [], [], []
    with path.open("r", newline="") as f:
        rdr = csv.reader(f)
        _hdr = next(rdr)
        for row in rdr:
            ms.append(int(row[0]))
            mids.append(float(row[1]))
            toks.append(int(row[2]))
            feats.append([float(v) for v in row[3:3 + L2_FEATURES]])
    return np.array(ms), np.array(mids), np.array(toks, dtype=np.int64), np.array(feats, dtype=np.float32)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--csv", type=Path, required=True)
    ap.add_argument("--horizon-ms", type=int, default=3000)
    ap.add_argument("--move-bps", type=float, default=1.5)
    ap.add_argument("--window", type=int, default=8)
    ap.add_argument("--epochs", type=int, default=20)
    ap.add_argument("--out", type=Path, required=True)
    args = ap.parse_args()

    ms, mids, toks, X = load_csv(args.csv)
    n = len(ms)
    if n < args.window + 50:
        raise SystemExit(f"Need at least {args.window + 50} L2 snapshots, got {n}")

    # Strictly causal forward mid-price return labeling at +horizon_ms
    fut_idx = np.searchsorted(ms, ms + args.horizon_ms, side="left")
    valid = (np.arange(n) >= args.window) & (fut_idx < n) & (mids > 0)
    idx = np.flatnonzero(valid)
    ret_bps = (mids[fut_idx[idx]] - mids[idx]) / mids[idx] * 1e4
    Y = np.where(ret_bps > args.move_bps, 0, np.where(ret_bps < -args.move_bps, 1, 2)).astype(np.int64)

    cut = int(len(idx) * 0.7)
    tr_idx, va_idx = idx[:cut], idx[cut:]
    mean = np.where(L2_SIGN_MASK < 0, 0.0, X[tr_idx].mean(axis=0))
    std = np.maximum(np.sqrt(np.mean((X[tr_idx] - mean) ** 2, axis=0)), 1e-3)
    Xn = np.clip((X - mean) / std, -8.0, 8.0).astype(np.float32)

    offs = np.arange(-(args.window - 1), 1, dtype=np.int64)
    S_tr = torch.from_numpy(Xn[tr_idx[:, None] + offs[None, :]])
    T_tr = torch.from_numpy(toks[tr_idx])
    Y_tr = torch.from_numpy(Y[:cut])
    S_va = torch.from_numpy(Xn[va_idx[:, None] + offs[None, :]])
    T_va = torch.from_numpy(toks[va_idx])
    Y_va = torch.from_numpy(Y[cut:])

    model = L2GdpEngramNet()
    opt = torch.optim.AdamW(model.parameters(), lr=3e-3, weight_decay=0.1)
    best_vl, best_sd = 1e9, None
    for ep in range(args.epochs):
        model.train()
        perm = torch.randperm(len(S_tr))
        for s in range(0, len(S_tr), 256):
            b = perm[s:s + 256]
            loss = F.cross_entropy(model(S_tr[b], T_tr[b]), Y_tr[b])
            opt.zero_grad(); loss.backward(); opt.step()
        model.eval()
        with torch.no_grad():
            vl = float(F.cross_entropy(model(S_va, T_va), Y_va).item())
            if vl < best_vl:
                best_vl = vl
                best_sd = {k: v.clone() for k, v in model.state_dict().items()}
    if best_sd:
        model.load_state_dict(best_sd)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(model.export_rust_json(mean, std)))
    print(f"Trained L2HftScorer on {len(S_tr)} train / {len(S_va)} val snapshots | best val NLL={best_vl:.4f} -> {args.out}")


if __name__ == "__main__":
    main()
