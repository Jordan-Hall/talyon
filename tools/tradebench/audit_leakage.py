"""Automated Zero-Leakage & Degenerate-Policy Audit for Talyon-TradeBench v2.1."""
from __future__ import annotations

import json
import pathlib
from collections import Counter

ROOT = pathlib.Path(__file__).resolve().parents[2]
KEY_PATH = ROOT / "build" / "tradebench_150" / "gauntlet_150_key.json"
RESP_DIR = ROOT / "build" / "tradebench_150" / "responses"


def main() -> None:
    keys = json.loads(KEY_PATH.read_text(encoding="utf-8"))["keys"]

    # 1. Check action distribution + compare against naive dummy baselines on X_blind_exit
    always_part = sum(k["r_by_action"]["TAKE_PARTIAL_50_BE"] for k in keys if k["track"] == "X_blind_exit")
    always_exit = sum(k["r_by_action"]["EXIT_NOW"] for k in keys if k["track"] == "X_blind_exit")
    always_hold = sum(k["r_by_action"]["HOLD"] for k in keys if k["track"] == "X_blind_exit")
    print(f"Dummy Exit Baselines (50 exits): ALWAYS_PARTIAL={always_part:+.2f}R | ALWAYS_EXIT={always_exit:+.2f}R | ALWAYS_HOLD={always_hold:+.2f}R\n")

    for rp in sorted(RESP_DIR.glob("*.json")):
        doc = json.loads(rp.read_text(encoding="utf-8"))
        p = doc["predictions"]
        ec = Counter(str(p.get(k["id"], "")).upper() for k in keys if k["track"] == "E_blind_entry")
        xc = Counter(str(p.get(k["id"], "")).upper() for k in keys if k["track"] == "X_blind_exit")
        xr = sum(k["r_by_action"].get(str(p.get(k["id"], "")).upper(), 0.0) for k in keys if k["track"] == "X_blind_exit")
        print(f"{doc['display_name'][:40]:<40} | ENT={dict(ec)} | EXT({xr:+6.2f}R)={dict(xc)}")


if __name__ == "__main__":
    main()
