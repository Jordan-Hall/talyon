#!/usr/bin/env python3
"""Score Track 3D (600 blind entries, 2024-2026) and show whether any result is distinguishable from luck.

Every model is measured per trade and in total, with a week-clustered bootstrap. `luck_p` is how often
picking the same number of BUYs and SELLs at random does at least as well, which removes the credit a
model gets just for leaning the way the period went. `luck_p_holm` corrects it for the number of models.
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
import score_v1 as sv  # noqa: E402

V1 = ROOT / "build" / "tradebench_v1"
OUT = ROOT / "docs" / "releases" / "tradebench_v1_extended600_report.json"
N_LUCK = 20_000


def luck_p(sig: np.ndarray, lr: np.ndarray, sr: np.ndarray, seed: int = 7) -> float:
    rng = np.random.default_rng(seed)
    obs = float(np.where(sig == 1, lr, np.where(sig == -1, sr, 0.0)).sum())
    hits = 0
    for _ in range(N_LUCK):
        s = rng.permutation(sig)
        hits += float(np.where(s == 1, lr, np.where(s == -1, sr, 0.0)).sum()) >= obs - 1e-9
    return (hits + 1) / (N_LUCK + 1)


def evaluate(name: str, family: str, preds: dict[str, str], keys: list[dict[str, Any]]) -> dict[str, Any]:
    a = [str(preds.get(k["id"], "")).upper() for k in keys]
    sig = np.array([1 if x == "BUY" else -1 if x == "SELL" else 0 for x in a])
    arr = {c: np.array([float(k[c]) for k in keys]) for c in ("lr_1x", "sr_1x", "lr_2x", "sr_2x")}
    r1 = np.where(sig == 1, arr["lr_1x"], np.where(sig == -1, arr["sr_1x"], 0.0))
    r2 = np.where(sig == 1, arr["lr_2x"], np.where(sig == -1, arr["sr_2x"], 0.0))
    weeks = np.array([sv._iso_week_id(k["ts"]) for k in keys])
    years = np.array([k["year"] for k in keys])
    n = int((sig != 0).sum())
    return {
        "model": name, "family": family, "trades": n, "buy": int((sig == 1).sum()), "sell": int((sig == -1).sum()),
        "invalid": sum(x not in ("BUY", "SELL", "WAIT") for x in a),
        "net_r_1x": round(float(r1.sum()), 2), "net_r_2x": round(float(r2.sum()), 2),
        "avg_r_per_trade_1x": round(float(r1.sum()) / n, 3) if n else 0.0,
        "win_rate_pct": round(float((r1[sig != 0] > 0).mean() * 100), 1) if n else 0.0,
        "by_year_1x": {str(y): round(float(r1[years == y].sum()), 2) for y in sorted(set(years.tolist()))},
        "vs_wait": sv._week_cluster_bootstrap_two_sided(r1, np.zeros_like(r1), weeks),
        "luck_p": round(luck_p(sig, arr["lr_1x"], arr["sr_1x"]), 4) if n else 1.0,
    }


def main() -> None:
    keys = json.loads((V1 / "extended_private_key.json").read_text(encoding="utf-8"))["keys"]
    rows = []
    for p in sorted((V1 / "extended_responses").glob("*.json")):
        d = json.loads(p.read_text(encoding="utf-8"))
        rows.append(evaluate(d["display_name"], d["family"], d["predictions"], keys))
    models = [r for r in rows if r["trades"]]
    run = 0.0
    for i, r in enumerate(sorted(models, key=lambda r: r["luck_p"])):
        run = max(run, min(1.0, r["luck_p"] * (len(models) - i)))
        r["luck_p_holm"] = round(run, 4)
    for name, fn in (("Always BUY", lambda k: "BUY"), ("Always SELL", lambda k: "SELL"), ("Always WAIT", lambda k: "WAIT"),
                     ("Classical EMA-20 Trend", lambda k: bs.canonical_ema20_action(k["snap"])),
                     ("Classical RSI-14 MeanRev", lambda k: bs.canonical_rsi14_action(k["snap"]))):
        rows.append(evaluate(f"Baseline: {name}", "baseline", {k["id"]: fn(k) for k in keys}, keys))
    rows.sort(key=lambda r: r["net_r_2x"], reverse=True)
    OUT.write_text(json.dumps({"benchmark": "Talyon-TradeBench v1.2 Track 3D (600 blind entries, 2024-2026)",
                               "rank_metric": "net_r_2x", "luck_note": __doc__, "rows": rows}, indent=2), encoding="utf-8")
    print(f"{'Model':<56} {'n':>4} {'1x R':>8} {'2x R':>8} {'R/trade':>8} {'win%':>5} {'95% range (1x)':>18} {'luck p':>7} {'adj p':>6}")
    for r in rows:
        ci = r["vs_wait"]
        print(f"{r['model'][:56]:<56} {r['trades']:>4} {r['net_r_1x']:>+8.2f} {r['net_r_2x']:>+8.2f} {r['avg_r_per_trade_1x']:>+8.3f} "
              f"{r['win_rate_pct']:>5.1f} {ci['ci_lo']:>+8.1f}..{ci['ci_hi']:>+7.1f} {r['luck_p']:>7.3f} {r.get('luck_p_holm', float('nan')):>6.2f}")


if __name__ == "__main__":
    main()
