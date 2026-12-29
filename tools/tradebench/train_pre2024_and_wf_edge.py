#!/usr/bin/env python3
"""Train & Export Strictly Purged Per-Year Walk-Forward Standalone Edge Weights (`NexusEdge16f`, 5,494 params)
so Track 3 (`2024-2026`), Track 4 (`2021-2026`), and Track 6 (`2021-2026`) have ZERO Temporal Overlap!

Resolves Cross-Lab Audit P0-2 PERMANENTLY:
  - For each test year `yr` in `2021..2026`:
      * Training set: strictly `ts_exit < Jan 1 (yr - 1)` (NO bar whose trade closes in `yr-1` or later!)
      * Threshold calibration set: strictly `Jan 1 (yr - 1) <= ts_open` AND `ts_exit < Jan 1 (yr)`
      * Test year `yr`: 100% STRICTLY UNSEEN POST-CUTOFF OUT-OF-SAMPLE!
  - Exports:
      * `build/tradebench_wf6yr/wf_edge_folds/edge_fold_{yr}.safetensors` for `yr in 2021..2026`
      * `data/models/nexus_v92_pre2024_edge.safetensors` (= `edge_fold_2024.safetensors`: trained strictly `< 2023-01-01`, calibrated on `2023`, 100% strictly post-cutoff OOS for ALL Track 3 `2024-2026` items!)
  - Exact Sign-Equivariant `NexusEdge16f` architecture (5,494 params, `0.00e+00` symmetry error, verified with `verify_open_weights.py`).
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

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import train_nexus_v5 as nv5  # noqa: E402
import train_nexus_v6 as nv6  # noqa: E402
import train_nexus_v92_30yr_gpu as seq_eng  # noqa: E402
import verify_open_weights as vow  # noqa: E402
from snapshots import load_bars  # noqa: E402

FX_SYMS = ["EURUSD", "GBPUSD", "USDJPY", "AUDUSD"]
FOLD_DIR = ROOT / "build" / "tradebench_wf6yr" / "wf_edge_folds"
PRE2024_OUT = ROOT / "data" / "models" / "nexus_v92_pre2024_edge.safetensors"


def _load_h1_from_m1_f64(sym: str) -> dict[str, np.ndarray] | None:
    """H1 bars and features from the same loader that makes the blind snapshots, so inputs mean the same in both."""
    if nv5.find_f64_path(sym, nv6.SEARCH_DIRS) is None:
        return None
    q = load_bars(sym, 60)
    return seq_eng.build_universal_16f(q["ts"], q["o"], q["h"], q["l"], q["c"], q["v"], horizon=6, cost_atr=0.0,
                                       real_spread=q["spr"], real_tick_cvd=q["ofi"])


def _write_safetensors(path: pathlib.Path, tensors: dict[str, np.ndarray], meta: dict[str, str]) -> None:
    hdr: dict[str, Any] = {"__metadata__": meta}
    chunks = []
    off = 0
    for name, arr in tensors.items():
        a = np.ascontiguousarray(arr, dtype=np.float32)
        raw = a.tobytes()
        hdr[name] = {"dtype": "F32", "shape": list(a.shape), "data_offsets": [off, off + len(raw)]}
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


def _train_edge_fold(
    X_tr: np.ndarray, Y_tr: np.ndarray, r_tr: np.ndarray,
    X_va: np.ndarray, lr1_va: np.ndarray, sr1_va: np.ndarray,
    seed: int,
) -> tuple[seq_eng.EdgeStudentV92, float, float]:
    torch.manual_seed(seed)
    np.random.seed(seed)
    model = seq_eng.EdgeStudentV92(fdim=16, hdim=64)
    opt = torch.optim.AdamW(model.parameters(), lr=2.5e-3, weight_decay=2e-3)

    sm_np = seq_eng.SIGN_MASK.astype(np.float32)
    sm_t = torch.from_numpy(sm_np)
    cls_cnt = np.bincount(Y_tr, minlength=3).astype(np.float32)
    cls_w = len(Y_tr) / (3.0 * np.maximum(cls_cnt, 1.0))
    W_tr = cls_w[Y_tr] * (1.0 + 0.35 * np.clip(r_tr, 0.0, 2.0))

    Xt = torch.from_numpy(X_tr.astype(np.float32))
    Yt = torch.from_numpy(Y_tr.astype(np.int64))
    Wt = torch.from_numpy(W_tr.astype(np.float32))

    n = len(Xt)
    bs = 1024
    model.train()
    for _ in range(18):
        perm = torch.randperm(n)
        for i in range(0, n, bs):
            idx = perm[i:i + bs]
            xb = Xt[idx]
            opt.zero_grad(set_to_none=True)
            logits = model(xb, xb * sm_t)
            loss = (F.cross_entropy(logits, Yt[idx], reduction="none") * Wt[idx]).mean()
            loss.backward()
            opt.step()

    # Calibrate (thr, gap) strictly on validation year (`yr - 1`) ONLY!
    model.eval()
    with torch.no_grad():
        xva_t = torch.from_numpy(X_va.astype(np.float32))
        logits_va = model(xva_t, xva_t * sm_t).numpy()
    e = np.exp(logits_va - logits_va.max(axis=1, keepdims=True))
    p = e / e.sum(axis=1, keepdims=True)
    best_thr, best_gap = seq_eng.calibrate_val_threshold(p, lr1_va, sr1_va, min_rate=0.05, max_rate=0.28)
    return model, best_thr, best_gap


def main() -> None:
    import math as _m
    globals()["math"] = _m
    t0 = time.perf_counter()
    print("=== Training Strictly Purged Per-Year Walk-Forward Standalone Edge Weights (2021..2026) ===", flush=True)
    ds_map = {}
    for sym in FX_SYMS:
        d = _load_h1_from_m1_f64(sym)
        if d is not None:
            yr0 = dt.datetime.fromtimestamp(int(d["ts"][0]), tz=dt.timezone.utc).year
            yr1 = dt.datetime.fromtimestamp(int(d["ts"][-1]), tz=dt.timezone.utc).year
            print(f"  Loaded {sym}: {len(d['Y']):,} H1 bars ({yr0}-{yr1})", flush=True)
            ds_map[sym] = d
    if not ds_map:
        raise RuntimeError("No local FX .f64 archives found!")

    FOLD_DIR.mkdir(parents=True, exist_ok=True)
    PRE2024_OUT.parent.mkdir(parents=True, exist_ok=True)

    summary = {}
    for yr in range(2021, 2027):
        val_start = int(dt.datetime(yr - 1, 1, 1, tzinfo=dt.timezone.utc).timestamp())
        test_start = int(dt.datetime(yr, 1, 1, tzinfo=dt.timezone.utc).timestamp())

        X_tr_l, Y_tr_l, r_tr_l = [], [], []
        X_va_l, lr_va_l, sr_va_l = [], [], []
        for d in ds_map.values():
            # Strictly purged: training trade EXIT must close BEFORE val_start; val EXIT must close BEFORE test_start!
            m_tr = d["ts_exit"] < val_start
            m_va = (d["ts"] >= val_start) & (d["ts_exit"] < test_start)
            if m_tr.sum() > 200:
                X_tr_l.append(d["X"][m_tr]); Y_tr_l.append(d["Y"][m_tr])
                r_tr_l.append(np.maximum(np.maximum(d["lr1"][m_tr], d["sr1"][m_tr]), 0.0))
            if m_va.sum() > 100:
                X_va_l.append(d["X"][m_va]); lr_va_l.append(d["lr1"][m_va]); sr_va_l.append(d["sr1"][m_va])

        X_tr = np.concatenate(X_tr_l, axis=0)
        Y_tr = np.concatenate(Y_tr_l, axis=0)
        r_tr = np.concatenate(r_tr_l, axis=0)
        X_va = np.concatenate(X_va_l, axis=0)
        lr_va = np.concatenate(lr_va_l, axis=0)
        sr_va = np.concatenate(sr_va_l, axis=0)

        model, thr, gap = _train_edge_fold(X_tr, Y_tr, r_tr, X_va, lr_va, sr_va, seed=202600 + yr)
        out_p = FOLD_DIR / f"edge_fold_{yr}.safetensors"
        meta = {
            "talyon.arch": "NexusEdge16f_SignEquivariant",
            "talyon.fold_test_year": str(yr),
            "talyon.trained_before_utc": f"{yr - 1}-01-01",
            "talyon.calibrated_year": str(yr - 1),
            "talyon.entry_thr": f"{thr:.4f}",
            "talyon.entry_gap": f"{gap:.4f}",
        }
        # Save via exact safetensors writer including sign_mask
        tens = {k: v.detach().cpu().numpy().astype(np.float32) for k, v in model.state_dict().items()}
        tens["sign_mask"] = seq_eng.SIGN_MASK.astype(np.float32)
        _write_safetensors(out_p, tens, meta)

        # Verify exact sign-symmetry (`0.00e+00`)!
        ld_tens, _ = vow.load_safetensors_with_meta(out_p)
        rng = np.random.default_rng(yr)
        xr = rng.normal(0.0, 1.0, size=(32, 16)).astype(np.float32)
        xr[:, 14] = np.abs(xr[:, 14]) * 0.05
        z1 = vow._np_edge_forward(ld_tens, xr)
        z2 = vow._np_edge_forward(ld_tens, xr * seq_eng.SIGN_MASK[None, :].astype(np.float32))
        sym_err = float(max(np.max(np.abs(z1[:, 0] - z2[:, 1])), np.max(np.abs(z1[:, 1] - z2[:, 0])), np.max(np.abs(z1[:, 2] - z2[:, 2]))))
        assert sym_err < 1e-5, f"Symmetry check failed for fold {yr}: {sym_err}"

        if yr == 2024:
            PRE2024_OUT.write_bytes(out_p.read_bytes())

        sha = hashlib.sha256(out_p.read_bytes()).hexdigest()[:12]
        summary[str(yr)] = {"train_bars": int(len(X_tr)), "val_bars": int(len(X_va)), "thr": thr, "gap": gap, "sym_err": sym_err, "sha256_12": sha}
        print(f"  Fold {yr}: train(<{yr-1})={len(X_tr):,} | cal({yr-1})={len(X_va):,} | thr={thr:.2f} gap={gap:.2f} | sym_err={sym_err:.2e} | sha={sha}", flush=True)

    (FOLD_DIR / "manifest.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print(f"Done in {time.perf_counter()-t0:.1f}s -> {FOLD_DIR} + {PRE2024_OUT}")


if __name__ == "__main__":
    main()
