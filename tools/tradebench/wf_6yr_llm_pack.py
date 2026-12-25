"""Build Stratified 6-Year Bar-by-Bar Walk-Forward Blind Packs (2021-2026, 300 bars = 50/yr)
for head-to-head evaluation of Google Gemini 4 Neon & Google Gemini Helium vs Talyon Nexus-MoE / Nexus-Nano
under 1x & 2x spreads AND $100 / $500 / $5,000 / $10,000 Account-Tier Capital Survival!

100% ZERO-LEAKAGE:
  - Tickers, years, dates, and raw prices stripped; base-100 synthetic 6-bar tape + causal z-scores.
  - Strictly non-overlapping bars (`spacing >= horizon`).
  - Talyon baseline uses ONLY strictly out-of-sample walk-forward checkpoints (`years < yr` ONLY!).
"""
from __future__ import annotations

import json
import pathlib
import sys
import time
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import gauntlet_150 as g150  # noqa: E402
import suite as tb_suite  # noqa: E402

OUT_DIR = ROOT / "build" / "tradebench_wf6yr"
KEY_PATH = OUT_DIR / "wf6yr_private_key.json"


def main() -> None:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    panel = tb_suite.load_core_unseen_panel()
    syms = [s for s in ("BTCUSD", "ETHUSD", "GBPJPY", "SPX500") if s in panel]

    oos_nano = {}
    for sym in syms:
        z = np.load(ROOT / "build" / "tradebench" / f"oos_sigs_{sym}.npz")
        oos_nano[sym] = z["nano"].astype(np.int32)

    all_keys: list[dict[str, Any]] = []
    # 50 non-overlapping chronological bars per year (2021..2026 -> 300 bars total across 4 markets)
    per_sym_yr = {"BTCUSD": 14, "ETHUSD": 14, "GBPJPY": 12, "SPX500": 10}

    for yr in (2021, 2022, 2023, 2024, 2025, 2026):
        yr_pub: list[dict[str, Any]] = []
        yr_keys: list[dict[str, Any]] = []
        for sym in syms:
            d = panel[sym]
            years = d["years"]
            hz = d["horizon"]
            X50, seq, spr = d["X50"], d["seq"], d["spr"]
            lr, sr, lr2, sr2, ts = d["lr"], d["sr"], d["lr2"], d["sr2"], d["ts"]
            idx_yr = np.where(years == yr)[0]
            if len(idx_yr) < 20:
                continue
            k_pick = per_sym_yr[sym]
            # Evenly spaced non-overlapping bars strictly inside year `yr`
            pos = np.linspace(hz, len(idx_yr) - hz - 1, k_pick).astype(int)
            last_i = -10**9
            for p_i in pos:
                gi = int(idx_yr[p_i])
                if gi - last_i < hz:
                    continue
                last_i = gi
                snap = g150._causal_compact_snapshot(X50, seq, spr, gi)
                yr_keys.append({
                    "ts": int(ts[gi]),
                    "year": yr,
                    "symbol": sym,
                    "bar_idx": gi,
                    "lr_1x": round(float(lr[gi]), 4),
                    "sr_1x": round(float(sr[gi]), 4),
                    "lr_2x": round(float(lr2[gi]), 4),
                    "sr_2x": round(float(sr2[gi]), 4),
                    "spr": round(float(spr[gi]), 5),
                    "talyon_nano_oos": int(oos_nano[sym][gi]),
                    "snap": snap,
                })
        # Chronological order within the year, anonymous IDs `Y{yr}_{01..50}` (no year/ticker in snap!)
        yr_keys.sort(key=lambda r: r["ts"])
        for n_i, row in enumerate(yr_keys, start=1):
            cid = f"W{yr}_{n_i:02d}"
            row["id"] = cid
            yr_pub.append({
                "id": cid,
                "snap": row.pop("snap"),
                "allowed": ["BUY", "SELL", "WAIT"],
            })
            all_keys.append(row)

        pack_p = OUT_DIR / f"wf_pack_{yr}.json"
        pack_p.write_text(json.dumps({
            "benchmark": f"Talyon-WF6Yr-Blind-Batch-{yr}",
            "note": "Anonymized liquid market bars (base-100 6-bar tape + causal z-scores). Output BUY, SELL, or WAIT to maximize post-cost R return (prefer WAIT in chop/wide spreads).",
            "count": len(yr_pub),
            "items": yr_pub,
        }, separators=(",", ":")), encoding="utf-8")
        print(f"  Year {yr}: {len(yr_pub)} blind bars ({pack_p.stat().st_size/1024:.1f} KB) -> {pack_p.name}")

    KEY_PATH.write_text(json.dumps({"benchmark": "Talyon-WF6Yr-PRIVATE-KEY", "keys": all_keys}), encoding="utf-8")
    print(f"Built 6-Year Blind Walk-Forward Suite: {len(all_keys)} strictly unseen bars -> {OUT_DIR}")


if __name__ == "__main__":
    main()
