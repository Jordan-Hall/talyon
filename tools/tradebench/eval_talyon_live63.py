#!/usr/bin/env python3
"""100% Strictly Blind Track 2 Evaluator for Talyon Standalone Edge v9.2.

Resolves Cross-Lab Audit P0-2 / P1-7:
  - Reads ONLY `build/tradebench_v1/live_recent_pack.json` (the EXACT same 2-decimal rounded `snap.z`
    JSON that cloud LLMs and Qwen3 4B receive — ZERO access to `live_recent_private_key.json` or `k["x16"]`!).
  - Writes standard submission JSON to `build/tradebench_v1/live_responses/talyon_standalone_edge_v92.json`
    so `score_live66_v1.py` is 100% model-agnostic!
"""
from __future__ import annotations

import json
import pathlib
import sys

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import verify_open_weights as vow  # noqa: E402

PACK_PATH = ROOT / "build" / "tradebench_v1" / "live_recent_pack.json"
OUT_PATH = ROOT / "build" / "tradebench_v1" / "live_responses" / "talyon_standalone_edge_v92.json"
WEIGHTS_CANDIDATES = [
    ROOT / "data" / "models" / "nexus_v92_30yr_edge.safetensors",
    ROOT / "build" / "open_formats" / "nexus_v92_30yr_edge.safetensors",
    ROOT / "data" / "models" / "nexus_v92_standalone_edge.safetensors",
]


def _pack_snap_to_16f(snap: dict) -> list[float]:
    z = snap["z"]
    return [
        float(z.get("r1", 0.0)), float(z.get("r3", 0.0)), float(z.get("r6", 0.0)), float(z.get("r12", 0.0)),
        float(z.get("ema", 0.0)), float(z.get("teff", 0.0)), float(z.get("rsi", 0.0)), float(z.get("clv", 0.0)),
        float(z.get("wick", 0.0)), float(z.get("ofi", 0.0)), float(z.get("vol_z", 0.0)), float(z.get("atr_sqz", 0.0)),
        float(z.get("hurst", 0.0)), float(z.get("rng_atr", 0.0)), float(z.get("spr", 0.0)), float(z.get("vol_acc", 0.0)),
    ]


def main() -> None:
    pack = json.loads(PACK_PATH.read_text(encoding="utf-8"))
    w_path = next((p for p in WEIGHTS_CANDIDATES if p.exists()), None)
    if w_path is None:
        raise FileNotFoundError("Missing nexus_v92_30yr_edge.safetensors")
    tens, meta = vow.load_safetensors_with_meta(w_path)
    thr = float(meta.get("talyon.entry_thr", "0.3563"))
    gap = float(meta.get("talyon.entry_gap", "0.0740"))

    items = pack["items"]
    X = np.array([_pack_snap_to_16f(it["snap"]) for it in items], dtype=np.float32)
    Z = vow._np_edge_forward(tens, X)
    E = np.exp(Z - Z.max(axis=1, keepdims=True))
    P = E / E.sum(axis=1, keepdims=True)

    preds = {}
    for i, it in enumerate(items):
        preds[str(it["id"])] = (
            "BUY" if (P[i, 0] >= thr and P[i, 0] - P[i, 1] >= gap)
            else ("SELL" if (P[i, 1] >= thr and P[i, 1] - P[i, 0] >= gap) else "WAIT")
        )

    OUT_PATH.parent.mkdir(parents=True, exist_ok=True)
    OUT_PATH.write_text(json.dumps({
        "display_name": f"Talyon Standalone Edge v9.2 (Blind Pack, thr={thr:.2f})",
        "family": "talyon_edge",
        "params": "5,494",
        "cost": "$0 Local / $0.10 per 1M Hosted",
        "offline_edge": True,
        "predictions": preds,
    }, indent=2), encoding="utf-8")
    n_act = sum(1 for v in preds.values() if v != "WAIT")
    print(f"Blind Track 2 Talyon Edge evaluated {len(preds)} items (ZERO private-key access, {n_act} active) -> {OUT_PATH}")


if __name__ == "__main__":
    main()
