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
import metrics_v14 as m14  # noqa: E402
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


def evaluate(
    name: str, family: str, preds: dict[str, str], keys: list[dict[str, Any]], span_years: float, regimes: list[str]
) -> tuple[dict[str, Any], np.ndarray]:
    a = [str(preds.get(k["id"], "")).upper() for k in keys]
    sig = np.array([1 if x == "BUY" else -1 if x == "SELL" else 0 for x in a], dtype=np.int8)
    arr = {c: np.array([float(k[c]) for k in keys], dtype=np.float64) for c in ("lr_1x", "sr_1x", "lr_2x", "sr_2x")}
    r1 = np.where(sig == 1, arr["lr_1x"], np.where(sig == -1, arr["sr_1x"], 0.0))
    r2 = np.where(sig == 1, arr["lr_2x"], np.where(sig == -1, arr["sr_2x"], 0.0))
    weeks = np.array([sv._iso_week_id(k["ts"]) for k in keys])
    years = np.array([k["year"] for k in keys])
    act = sig != 0
    n = int(act.sum())
    r1_tr, r2_tr = r1[act], r2[act]
    gw1, gl1 = float(r1_tr[r1_tr > 0].sum()) if n else 0.0, float(-r1_tr[r1_tr < 0].sum()) if n else 0.0
    gw2, gl2 = float(r2_tr[r2_tr > 0].sum()) if n else 0.0, float(-r2_tr[r2_tr < 0].sum()) if n else 0.0
    pf1 = round(gw1 / gl1, 3) if gl1 > 1e-9 else (99.0 if gw1 > 0 else 0.0)
    pf2 = round(gw2 / gl2, 3) if gl2 > 1e-9 else (99.0 if gw2 > 0 else 0.0)
    wr = round(float((r1_tr > 0).mean() * 100), 1) if n else 0.0
    tq = m14.compute_trade_quality(
        trades=n,
        win_rate_pct=wr,
        net_r_1x=round(float(r1.sum()), 2),
        net_r_2x=round(float(r2.sum()), 2),
        pf_1x=pf1,
        span_years=span_years,
        total_opportunities=len(keys),
        r1_trades=r1_tr,
        r2_trades=r2_tr,
    )
    mr = m14.matched_direction_permutation_test(sig, arr["lr_1x"], arr["sr_1x"], n_perm=N_LUCK, seed=7)
    row = {
        "model": name, "family": family, "trades": n, "buy": int((sig == 1).sum()), "sell": int((sig == -1).sum()),
        "invalid": sum(x not in ("BUY", "SELL", "WAIT") for x in a),
        "net_r_1x": round(float(r1.sum()), 2), "net_r_2x": round(float(r2.sum()), 2),
        "pf_1x": pf1, "pf_2x": pf2,
        "win_rate_pct": wr,
        "alpha_vs_bh_1x": round(float(r1.sum() - arr["lr_1x"].sum()), 2),
        "alpha_vs_bh_2x": round(float(r2.sum() - arr["lr_2x"].sum()), 2),
        "by_year_1x": {str(y): round(float(r1[years == y].sum()), 2) for y in sorted(set(years.tolist()))},
        "vs_wait": sv._week_cluster_bootstrap_two_sided(r1, np.zeros_like(r1), weeks),
        "vs_bh": m14.paired_bootstrap_ci(r1, arr["lr_1x"], cluster_ids=weeks, n_boot=2000, seed=20261229),
        "luck_p": mr["luck_p"] if n else 1.0,
        "matched_random_1x": mr,
        "regimes": m14.compute_regime_breakdown(r1, r2, act, arr["lr_1x"], regimes),
        **tq,
    }
    return row, r1


def main() -> None:
    keys = json.loads((V1 / "extended_private_key.json").read_text(encoding="utf-8"))["keys"]
    ts_vals = [int(k.get("ts", 0)) for k in keys if int(k.get("ts", 0)) > 0]
    span_years = max((max(ts_vals) - min(ts_vals)) / (86400.0 * 365.25), 1.0) if ts_vals else 3.0
    regimes = [m14.classify_causal_regime(k.get("snap")) for k in keys]
    weeks = np.array([sv._iso_week_id(k["ts"]) for k in keys])
    bh_r1 = np.array([float(k["lr_1x"]) for k in keys], dtype=np.float64)
    bh_r2 = np.array([float(k["lr_2x"]) for k in keys], dtype=np.float64)

    rows = []
    ai_series: dict[str, np.ndarray] = {}
    for p in sorted((V1 / "extended_responses").glob("*.json")):
        d = json.loads(p.read_text(encoding="utf-8"))
        row, vec = evaluate(d["display_name"], d["family"], d["predictions"], keys, span_years, regimes)
        rows.append(row)
        if row["trades"] > 0:
            ai_series[row["model"]] = vec

    models = [r for r in rows if r["trades"]]
    run = 0.0
    for i, r in enumerate(sorted(models, key=lambda r: r["luck_p"])):
        run = max(run, min(1.0, r["luck_p"] * (len(models) - i)))
        r["luck_p_holm"] = round(run, 4)
        r["matched_random_1x"]["luck_p_holm"] = round(run, 4)

    for name, fn in (("Always BUY", lambda k: "BUY"), ("Always SELL", lambda k: "SELL"), ("Always WAIT", lambda k: "WAIT"),
                     ("Classical EMA-20 Trend", lambda k: bs.canonical_ema20_action(k["snap"])),
                     ("Classical RSI-14 MeanRev", lambda k: bs.canonical_rsi14_action(k["snap"]))):
        row, _ = evaluate(f"Baseline: {name}", "baseline", {k["id"]: fn(k) for k in keys}, keys, span_years, regimes)
        rows.append(row)

    rows.sort(key=lambda r: r["net_r_2x"], reverse=True)
    mt = {
        "vs_wait_1x": m14.white_rc_and_hansen_spa(ai_series, np.zeros(len(keys), dtype=np.float64), cluster_ids=weeks, n_boot=2000, seed=20261229),
        "vs_bh_1x": m14.white_rc_and_hansen_spa(ai_series, bh_r1, cluster_ids=weeks, n_boot=2000, seed=20261229),
    }
    OUT.write_text(json.dumps({
        "benchmark": "Talyon-TradeBench v1.4 Track 3D (600 blind entries, 2024-2026)",
        "rank_metric": "net_r_2x",
        "span_years": round(span_years, 4),
        "luck_note": __doc__,
        "regime_summary": m14.compute_track_regime_summary(bh_r1, bh_r2, regimes),
        "multiple_testing": mt,
        "rows": rows,
    }, indent=2), encoding="utf-8")
    print(f"Multiple Testing (vs WAIT): {mt['vs_wait_1x']['verdict']}")
    print(f"{'Model':<46} {'n':>4} {'1x R':>8} {'2x R':>8} {'AvgRR':>5} {'R/tr':>7} {'TScore':>7} {'win%':>5} {'luck p':>7} {'adj p':>6}")
    for r in rows:
        rr_s = f"{r['avg_rr']:5.2f}" if r.get("avg_rr") is not None else "    -"
        print(f"{r['model'][:46]:<46} {r['trades']:>4} {r['net_r_1x']:>+8.2f} {r['net_r_2x']:>+8.2f} {rr_s} {r['avg_r_per_trade_1x']:>+7.3f} "
              f"{r['trade_score_1x']:>+7.2f} {r['win_rate_pct']:>5.1f} {r['luck_p']:>7.3f} {r.get('luck_p_holm', float('nan')):>6.2f}")


if __name__ == "__main__":
    main()
