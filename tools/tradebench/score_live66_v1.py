#!/usr/bin/env python3
"""100% Model-Agnostic Scorer for Talyon-TradeBench v1.1 Track 2 — Synchronized Nov 2026 Real-Tick 63-Item Pack.

Cross-Lab Audit Hardened (P1-6, P1-7, P1-8 Resolved):
  - ZERO inline private-key `k["x16"]` evaluation for Talyon — scores ONLY submission files in `live_responses/*.json`!
  - Supports both `dict` and `list` prediction payloads, logs malformed/missing counts explicitly.
  - Primary ranking strictly by `all_21.net_r_1x` (NEVER ranks losing `-24.25R` `Always BUY` above `0.00R` `Always WAIT`!).
  - Adds null-centered two-sided paired bootstrap CIs vs `Always WAIT` on all 63 items!
  - Clean `0`-trade `pf = 0.0` (never `null` -> `"inf"`!).
"""
from __future__ import annotations

import json
import pathlib
import sys
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import broker_specs as bs  # noqa: E402

OUT_DIR = ROOT / "build" / "tradebench_v1"
KEY_PATH = OUT_DIR / "live_recent_private_key.json"
RESP_DIR = OUT_DIR / "live_responses"
REPORT_PATH = OUT_DIR / "live_recent_66_leaderboard.json"
REL_REPORT_PATH = ROOT / "docs" / "releases" / "tradebench_v1_live63_leaderboard.json"


def _parse_preds(raw: Any) -> dict[str, str]:
    if isinstance(raw, list):
        return {str(it["id"]): str(it.get("answer", "")).strip().upper() for it in raw if isinstance(it, dict) and "id" in it}
    if isinstance(raw, dict):
        out = {}
        for k, v in raw.items():
            ans = v.get("answer", "") if isinstance(v, dict) else v
            out[str(k)] = str(ans).strip().upper()
        return out
    return {}


def _boot_two_sided(arr: np.ndarray, n_boot: int = 2000, seed: int = 2026) -> dict[str, Any]:
    obs = float(arr.sum())
    if len(arr) < 2 or float(np.std(arr)) < 1e-12:
        return {"ci_lo": round(obs, 2), "ci_hi": round(obs, 2), "p_two_sided": 1.0}
    rng = np.random.default_rng(seed)
    idx = rng.integers(0, len(arr), size=(n_boot, len(arr)))
    bs = arr[idx].sum(axis=1)
    cent = arr - float(np.mean(arr))
    ns = cent[idx].sum(axis=1)
    return {
        "ci_lo": round(float(np.percentile(bs, 2.5)), 2),
        "ci_hi": round(float(np.percentile(bs, 97.5)), 2),
        "p_two_sided": round(float(np.mean(np.abs(ns) >= abs(obs))), 4),
    }


def _eval_preds(name: str, family: str, keys: list[dict[str, Any]], preds: dict[str, str]) -> dict[str, Any]:
    def _sub(subset: list[dict[str, Any]]) -> dict[str, Any]:
        r1, r2, b_n, s_n, b_r, s_r, invalid = [], [], 0, 0, 0.0, 0.0, 0
        for k in subset:
            ans = preds.get(str(k["id"]), "")
            if ans == "BUY":
                v1, v2 = float(k["lr_1x"]), float(k["lr_2x"]); b_n += 1; b_r += v1
            elif ans == "SELL":
                v1, v2 = float(k["sr_1x"]), float(k["sr_2x"]); s_n += 1; s_r += v1
            elif ans == "WAIT":
                v1, v2 = 0.0, 0.0
            else:
                v1, v2 = 0.0, 0.0; invalid += 1
            r1.append(v1); r2.append(v2)
        a1, a2 = np.asarray(r1, dtype=np.float64), np.asarray(r2, dtype=np.float64)
        gw, gl = float(a1[a1 > 0].sum()), float(-a1[a1 < 0].sum())
        pf = round(gw / gl, 2) if gl > 1e-9 else (99.0 if gw > 0 else 0.0)
        return {
            "trades": int(b_n + s_n), "buy_n": b_n, "sell_n": s_n, "invalid": invalid,
            "buy_r_1x": round(b_r, 2), "sell_r_1x": round(s_r, 2),
            "net_r_1x": round(float(a1.sum()), 2), "net_r_2x": round(float(a2.sum()), 2),
            "pf": pf, "active_pass": (b_n + s_n) >= 5,
            "bootstrap_vs_wait_1x": _boot_two_sided(a1),
        }

    unseen = [k for k in keys if k.get("zero_shot_unseen")]
    core = [k for k in keys if not k.get("zero_shot_unseen")]
    s_all, s_unseen, s_core = _sub(keys), _sub(unseen), _sub(core)
    return {
        "model": name, "family": family,
        "all_63_items": s_all, "unseen_39_items": s_unseen, "core_24_items": s_core,
        # Backward-compatible aliases (21 markets x 3 = 63 items, 13 unseen x 3 = 39 items, 8 core x 3 = 24 items)
        "all_21": s_all, "unseen_13": s_unseen, "core_8": s_core,
    }


def main() -> None:
    keys = json.loads(KEY_PATH.read_text(encoding="utf-8"))["keys"]
    rows: list[dict[str, Any]] = []

    if RESP_DIR.exists():
        for rp in sorted(RESP_DIR.glob("*.json")):
            doc = json.loads(rp.read_text(encoding="utf-8"))
            rows.append(_eval_preds(doc.get("display_name", rp.stem), doc.get("family", "cloud_llm"), keys, _parse_preds(doc.get("predictions", {}))))

    base_specs = [
        ("Baseline: Always BUY", "naive_baseline", {k["id"]: "BUY" for k in keys}),
        ("Baseline: Always SELL", "naive_baseline", {k["id"]: "SELL" for k in keys}),
        ("Baseline: Always WAIT", "naive_baseline", {k["id"]: "WAIT" for k in keys}),
        ("Baseline: Classical EMA-20 Trend", "ta_baseline", {
            k["id"]: bs.canonical_ema20_action(k["snap"]) for k in keys
        }),
        ("Baseline: Classical RSI-14 MeanRev", "ta_baseline", {
            k["id"]: bs.canonical_rsi14_action(k["snap"]) for k in keys
        }),
    ]
    for bn, bf, bp in base_specs:
        rows.append(_eval_preds(bn, bf, keys, bp))

    # Standardized primary ranking: raw 1x Real Spread Net R descending (NEVER demotes 0.00R WAIT below -24R BUY!)
    rows.sort(key=lambda r: r["all_63_items"]["net_r_1x"], reverse=True)
    payload = {
        "benchmark": "Talyon-TradeBench v1.1 Track 2 (63 Blind Items across 21 Markets: 39 Unseen / 24 Core)",
        "primary_rank_metric": "all_63_items.net_r_1x",
        "rows": rows,
    }
    REPORT_PATH.write_text(json.dumps(payload, indent=2), encoding="utf-8")
    REL_REPORT_PATH.parent.mkdir(parents=True, exist_ok=True)
    REL_REPORT_PATH.write_text(json.dumps(payload, indent=2), encoding="utf-8")

    print("\n=== TRACK 2 — SYNCHRONIZED NOV 2026 REAL-TICK 63-ITEM BLIND PACK (RANKED BY RAW 1x NET R) ===")
    print(f"{'Model / Baseline':<46} | {'All63 1x':>8} | {'All63 2x':>8} | {'Tr':>3} | {'PF':>5} | {'p2s':>6} | {'Uns39 1x':>9}")
    print("-" * 108)
    for r in rows:
        a, u = r["all_63_items"], r["unseen_39_items"]
        print(f"{r['model'][:46]:<46} | {a['net_r_1x']:+8.2f} | {a['net_r_2x']:+8.2f} | {a['trades']:3d} | {a['pf']:5.2f} | {a['bootstrap_vs_wait_1x']['p_two_sided']:6.3f} | {u['net_r_1x']:+9.2f}")


if __name__ == "__main__":
    main()
