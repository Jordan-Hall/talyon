#!/usr/bin/env python3
"""Blind Track 3D answers from the Dory-Nexus v10 Heavy entry models (weights trained before 2023, calibrated on 2023)."""
from __future__ import annotations

import json

import eval_dory_nexus_v10_blind as ev

V1 = ev.ROOT / "build" / "tradebench_v1"
MODELS = ev.ROOT / "data" / "models"


def main() -> None:
    items = json.loads((V1 / "extended_pack.json").read_text(encoding="utf-8"))["items"]
    arms = ev.predict_entry_bundle(MODELS / "dory_nexus_v10_heavy_pre2024.safetensors",
                                   MODELS / "dory_nexus_v10_heavy_pre2024_trees.json", items)
    for arm, name in (("dory_elastic", "Talyon Dory v10 (network only)"), ("dory_hybrid", "Talyon Dory v10 (network + trees)")):
        (V1 / "extended_responses" / f"talyon_{arm}_v10.json").write_text(json.dumps(
            {"display_name": name, "family": "talyon_edge", "predictions": arms[arm]}, indent=2), encoding="utf-8")
        acts = list(arms[arm].values())
        print(name, {a: acts.count(a) for a in ("BUY", "SELL", "WAIT")})


if __name__ == "__main__":
    main()
