#!/usr/bin/env python3
"""Score ALL models (Talyon Standalone Edge + Google Gemini + Baselines) on
Talyon-TradeBench v1.0 Track 2 — Synchronized Nov 2026 Real-Tick Zero-Shot Pack (63 Shuffled Items)."""
from __future__ import annotations

import json
import pathlib
import sys
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import verify_open_weights as vow  # noqa: E402

OUT_DIR = ROOT / "build" / "tradebench_v1"
KEY_PATH = OUT_DIR / "live_recent_private_key.json"
RESP_DIR = OUT_DIR / "live_responses"
REPORT_PATH = OUT_DIR / "live_recent_66_leaderboard.json"


def _norm_ans(v: Any) -> str:
    if isinstance(v, dict):
        return str(v.get("answer", "WAIT")).strip().upper()
    return str(v).strip().upper()


def _eval_preds(name: str, family: str, keys: list[dict[str, Any]], preds: dict[str, Any]) -> dict[str, Any]:
    def _sub(subset: list[dict[str, Any]]) -> dict[str, Any]:
        r1, r2, b_n, s_n, b_r, s_r = [], [], 0, 0, 0.0, 0.0
        for k in subset:
            ans = _norm_ans(preds.get(k["id"], "WAIT"))
            if ans == "BUY":
                v1, v2 = float(k["lr_1x"]), float(k["lr_2x"]); b_n += 1; b_r += v1
            elif ans == "SELL":
                v1, v2 = float(k["sr_1x"]), float(k["sr_2x"]); s_n += 1; s_r += v1
            else:
                v1, v2 = 0.0, 0.0
            r1.append(v1); r2.append(v2)
        a1, a2 = np.asarray(r1, dtype=np.float64), np.asarray(r2, dtype=np.float64)
        gw, gl = float(a1[a1 > 0].sum()), float(-a1[a1 < 0].sum())
        pf = round(gw / gl, 2) if gl > 1e-9 else None
        return {
            "trades": int(b_n + s_n), "buy_n": b_n, "sell_n": s_n,
            "buy_r_1x": round(b_r, 2), "sell_r_1x": round(s_r, 2),
            "net_r_1x": round(float(a1.sum()), 2), "net_r_2x": round(float(a2.sum()), 2),
            "pf": pf, "active_pass": (b_n + s_n) >= 5,
        }

    unseen = [k for k in keys if k.get("zero_shot_unseen")]
    core = [k for k in keys if not k.get("zero_shot_unseen")]
    return {"model": name, "family": family, "all_21": _sub(keys), "unseen_13": _sub(unseen), "core_8": _sub(core)}


def main() -> None:
    keys = json.loads(KEY_PATH.read_text(encoding="utf-8"))["keys"]
    rows: list[dict[str, Any]] = []

    w_cand = [
        ROOT / "data" / "models" / "nexus_v92_30yr_edge.safetensors",
        ROOT / "build" / "open_formats" / "nexus_v92_30yr_edge.safetensors",
        ROOT / "data" / "models" / "nexus_v92_standalone_edge.safetensors",
    ]
    w_path = next((p for p in w_cand if p.exists()), None)
    if w_path is None:
        raise FileNotFoundError("Missing standalone edge weights (.safetensors)!")
    tens, meta = vow.load_safetensors_with_meta(w_path)
    thr = float(meta.get("talyon.entry_thr", "0.36"))
    gap = float(meta.get("talyon.entry_gap", "0.06"))

    X = np.array([k["x16"] for k in keys], dtype=np.float32)
    z = vow._np_edge_forward(tens, X)
    e = np.exp(z - z.max(axis=1, keepdims=True)); p = e / e.sum(axis=1, keepdims=True)
    tal_p = {
        k["id"]: ("BUY" if (p[i, 0] >= thr and p[i, 0] - p[i, 1] >= gap) else ("SELL" if (p[i, 1] >= thr and p[i, 1] - p[i, 0] >= gap) else "WAIT"))
        for i, k in enumerate(keys)
    }
    rows.append(_eval_preds(f"Talyon Standalone Edge (thr={thr:.2f})", "talyon_owned", keys, tal_p))

    if RESP_DIR.exists():
        for rp in sorted(RESP_DIR.glob("*.json")):
            doc = json.loads(rp.read_text(encoding="utf-8"))
            rows.append(_eval_preds(doc.get("display_name", rp.stem), doc.get("family", "cloud_llm"), keys, doc.get("predictions", {})))

    base_specs = [
        ("Baseline: Always BUY", "naive_baseline", {k["id"]: "BUY" for k in keys}),
        ("Baseline: Always SELL", "naive_baseline", {k["id"]: "SELL" for k in keys}),
        ("Baseline: Always WAIT", "naive_baseline", {k["id"]: "WAIT" for k in keys}),
        ("Baseline: Classical EMA-20 Trend", "ta_baseline", {
            k["id"]: ("BUY" if k["snap"]["z"]["ema"] > 0.35 else ("SELL" if k["snap"]["z"]["ema"] < -0.35 else "WAIT")) for k in keys
        }),
        ("Baseline: Classical RSI-14 MeanRev", "ta_baseline", {
            k["id"]: ("BUY" if k["snap"]["z"]["rsi"] < -0.45 else ("SELL" if k["snap"]["z"]["rsi"] > 0.45 else "WAIT")) for k in keys
        }),
    ]
    for bn, bf, bp in base_specs:
        rows.append(_eval_preds(bn, bf, keys, bp))

    rows.sort(key=lambda r: (r["all_21"]["active_pass"], r["all_21"]["net_r_2x"]), reverse=True)
    REPORT_PATH.write_text(json.dumps({"rows": rows}, indent=2), encoding="utf-8")

    print("\n=== TRACK 2 — SYNCHRONIZED NOV 2026 REAL-TICK ZERO-SHOT PACK (63 SHUFFLED ITEMS · 21 MARKETS · 13 UNSEEN) ===")
    print(f"{'Model / Baseline':<40} | {'All21 1x':>8} | {'All21 2x':>8} | {'Tr':>3} | {'PF':>5} | {'Unseen13 1x':>11} | {'Unseen13 2x':>11} | {'Act'}")
    print("-" * 116)
    for r in rows:
        a, u = r["all_21"], r["unseen_13"]
        pf_s = f"{a['pf']:5.2f}" if a["pf"] is not None else "  inf"
        print(f"{r['model'][:40]:<40} | {a['net_r_1x']:+8.2f} | {a['net_r_2x']:+8.2f} | {a['trades']:3d} | {pf_s} | {u['net_r_1x']:+11.2f} | {u['net_r_2x']:+11.2f} | {'YES' if a['active_pass'] else 'NO'}")


if __name__ == "__main__":
    main()
