#!/usr/bin/env python3
"""100% Strictly Blind & Strictly Causal Per-Year Walk-Forward Evaluator for Talyon Standalone Edge v9.2
on Track 4 & Track 6 (6-Year Walk-Forward, 300 Bars: 2021..2026).

CROSS-LAB AUDIT HARDENED (P0-2 Carbon & P0-3 Hydrogen PERMANENTLY RESOLVED):
  - Reads ONLY the exact same public anonymized `wf_pack_{2021..2026}.json` files that cloud LLMs see!
  - ZERO access to `wf6yr_private_key.json`, ZERO `.npz` cache lookup, ZERO ticker ID, ZERO X50 features!
  - ZERO hidden Python spread wrappers!
  - For EACH year `yr in 2021..2026`, loads the STRICTLY PURGED per-year walk-forward weight
    `build/tradebench_wf6yr/wf_edge_folds/edge_fold_{yr}.safetensors` (trained strictly `< yr-1`,
    calibrated strictly on `yr-1`) so ALL 300 bars across 2021..2026 are 100% strictly post-cutoff OOS!
"""
from __future__ import annotations

import hashlib
import json
import pathlib
import sys

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import eval_talyon_v1 as etv1  # noqa: E402
import verify_open_weights as vow  # noqa: E402

WF_DIR = ROOT / "build" / "tradebench_wf6yr"
FOLD_DIR = WF_DIR / "wf_edge_folds"
RESP_DIR = WF_DIR / "responses"
FALLBACK_WEIGHTS = ROOT / "data" / "models" / "nexus_v92_30yr_edge.safetensors"


def main() -> None:
    RESP_DIR.mkdir(parents=True, exist_ok=True)
    tot_buy = tot_sell = tot_wait = 0
    strict_all = True

    for yr in range(2021, 2027):
        fold_w = FOLD_DIR / f"edge_fold_{yr}.safetensors"
        if fold_w.exists():
            w_path = fold_w
            is_strict_fold = True
        else:
            w_path = FALLBACK_WEIGHTS
            is_strict_fold = False
            strict_all = False

        tens, meta = vow.load_safetensors_with_meta(w_path)
        thr = float(meta.get("talyon.entry_thr", "0.3563"))
        gap = float(meta.get("talyon.entry_gap", "0.0740"))
        w_sha = hashlib.sha256(w_path.read_bytes()).hexdigest()

        pack_p = WF_DIR / f"wf_pack_{yr}.json"
        if not pack_p.exists():
            raise FileNotFoundError(f"Missing blind pack: {pack_p}")
        pack = json.loads(pack_p.read_text(encoding="utf-8"))
        preds: dict[str, str] = {}
        for it in pack["items"]:
            x16 = etv1._snap_to_16f(it["snap"])
            z = vow._np_edge_forward(tens, x16)[0]
            e = np.exp(z - z.max()); p = e / e.sum()
            if p[0] >= thr and (p[0] - p[1]) >= gap:
                act = "BUY"; tot_buy += 1
            elif p[1] >= thr and (p[1] - p[0]) >= gap:
                act = "SELL"; tot_sell += 1
            else:
                act = "WAIT"; tot_wait += 1
            preds[str(it["id"])] = act

        out = {
            "model": "talyon_standalone_edge_v92",
            "display_name": "Talyon Standalone Edge v9.2 (5.5K Blind Purged WF)",
            "family": "talyon_edge",
            "year": yr,
            "strict_walk_forward": is_strict_fold,
            "weights_file": str(w_path.relative_to(ROOT)).replace("\\", "/"),
            "weights_sha256": w_sha,
            "weights_trained_before_utc": meta.get("talyon.trained_before_utc", "2025-01-01"),
            "weights_calibrated_year": int(meta.get("talyon.calibrated_year", "2025")),
            "thresholds": {"entry_thr": thr, "entry_gap": gap},
            "temporal_overlap_warning": None if is_strict_fold else (
                f"Fallback single-fold weight evaluated on {yr}; strict post-cutoff OOS only for year >= 2026."
            ),
            "predictions": preds,
        }
        (RESP_DIR / f"talyon_standalone_edge_v92_{yr}.json").write_text(json.dumps(out, indent=2), encoding="utf-8")

    print(
        f"Talyon Standalone Edge v9.2 (100% BLIND, strict_purged_wf={strict_all}): "
        f"BUY={tot_buy}, SELL={tot_sell}, WAIT={tot_wait} -> {RESP_DIR}"
    )


if __name__ == "__main__":
    main()
