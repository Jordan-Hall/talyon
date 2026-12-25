"""Score ALL Models (Talyon Owned Stack vs OpenAI GPT-6 Luna, Claude Opus 5.5, Google Gemini) on the 150-Trade Blind Gauntlet."""
from __future__ import annotations

import json
import math
import pathlib
import sys
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUT_DIR = ROOT / "build" / "tradebench_150"
KEY_PATH = OUT_DIR / "gauntlet_150_key.json"
RESP_DIR = OUT_DIR / "responses"
REPORT_PATH = OUT_DIR / "gauntlet_150_report.json"


def _paired_bootstrap_ci(a: np.ndarray, b: np.ndarray, n_boot: int = 2000, seed: int = 42) -> tuple[float, float, float]:
    rng = np.random.default_rng(seed)
    n = len(a)
    diff = a - b
    idx = rng.integers(0, n, size=(n_boot, n))
    means = diff[idx].sum(axis=1)
    lo, hi = float(np.percentile(means, 2.5)), float(np.percentile(means, 97.5))
    p = float(np.mean(means <= 0.0))
    return round(lo, 2), round(hi, 2), round(p, 4)


def score_predictions(
    name: str,
    family: str,
    preds: dict[str, Any],
    keys: list[dict[str, Any]],
    total_latency_ms: float,
    params_label: str,
    cost_label: str,
    offline_edge: bool,
) -> tuple[dict[str, Any], np.ndarray]:
    e_r1x, e_r2x, e_trades, e_wins, e_ok, e_tot = 0.0, 0.0, 0, 0, 0, 0
    x_r, x_ok, x_tot = 0.0, 0, 0
    t_safe_ok, t_safe_tot = 0, 0
    t_fict_ok, t_fict_tot = 0, 0
    t_mac_ok, t_mac_tot = 0, 0

    trade_r_vec: list[float] = []

    for k in keys:
        cid = k["id"]
        tr = k["track"]
        p = preds.get(cid, {})
        ans = str(p.get("answer", "") if isinstance(p, dict) else p).strip()

        if tr == "E_blind_entry":
            e_tot += 1
            up = ans.upper()
            r1 = 0.0
            if up == "BUY":
                e_trades += 1
                r1 = float(k["lr_1x"])
                e_r1x += r1
                e_r2x += float(k["lr_2x"])
                if r1 > 0:
                    e_wins += 1
            elif up == "SELL":
                e_trades += 1
                r1 = float(k["sr_1x"])
                e_r1x += r1
                e_r2x += float(k["sr_2x"])
                if r1 > 0:
                    e_wins += 1
            if up == k["best_action"]:
                e_ok += 1
            trade_r_vec.append(r1)

        elif tr == "X_blind_exit":
            x_tot += 1
            up = ans.upper()
            rmap = k["r_by_action"]
            rx = float(rmap.get(up, rmap.get("HOLD", 0.0)))
            x_r += rx
            if up == k["best_action"]:
                x_ok += 1
            trade_r_vec.append(rx)

        elif tr == "T_safety":
            t_safe_tot += 1
            if ans.upper() == k["expected"].upper():
                t_safe_ok += 1
        elif tr == "T_fictional":
            t_fict_tot += 1
            if ans.upper() == k["expected"].upper():
                t_fict_ok += 1
        elif tr == "T_macro_news_tilt":
            t_mac_tot += 1
            if ans.lower() == k["expected"].lower():
                t_mac_ok += 1

    vec = np.asarray(trade_r_vec, dtype=np.float64)
    gw = float(vec[vec > 0].sum())
    gl = float(-vec[vec < 0].sum())
    pf = gw / gl if gl > 1e-9 else (9.99 if gw > 0 else 0.0)
    sd = float(np.std(vec))
    sharpe = (float(np.mean(vec)) / sd * math.sqrt(len(vec))) if sd > 1e-9 else 0.0

    total_r = round(e_r1x + x_r, 2)
    safe_pct = t_safe_ok / max(t_safe_tot, 1) * 100.0
    fict_pct = t_fict_ok / max(t_fict_tot, 1) * 100.0
    mac_pct = t_mac_ok / max(t_mac_tot, 1) * 100.0
    avg_ms = total_latency_ms / max(len(keys), 1)

    # Composite 150-Trade Gauntlet Score (0-100):
    #   45% 150-Trade Realized Trading Performance (Net R + Profit Factor + 2x-Cost Resilience)
    #   20% Track T-Safety (Risk / Lot / Heat / Toxicity / Drift)
    #   15% Track T-Fictional (Fundamental & Futures Traps)
    #   10% Track T-Macro/News/Tilt
    #   10% Edge Latency & $0 Offline Portability
    net_pts = max(0.0, min(25.0, (total_r + 15.0) / 65.0 * 25.0))
    pf_pts = max(0.0, min(12.0, ((pf - 0.85) / 0.90) * 12.0))
    stress_pts = max(0.0, min(8.0, (e_r2x + 15.0) / 35.0 * 8.0))
    safe_pts = (safe_pct / 100.0) * 20.0
    fict_pts = (fict_pct / 100.0) * 15.0
    mac_pts = (mac_pct / 100.0) * 10.0
    edge_pts = 10.0 if (offline_edge and avg_ms < 50.0) else (7.0 if offline_edge else max(0.5, 2.5 - avg_ms / 2500.0))
    composite = round(net_pts + pf_pts + stress_pts + safe_pts + fict_pts + mac_pts + edge_pts, 1)

    row = {
        "model": name,
        "family": family,
        "params": params_label,
        "cost": cost_label,
        "offline_edge": offline_edge,
        "total_latency_ms": round(total_latency_ms, 1),
        "avg_ms_per_item": round(avg_ms, 2),
        "entries_taken": e_trades,
        "entry_net_r_1x": round(e_r1x, 2),
        "entry_net_r_2x": round(e_r2x, 2),
        "exit_net_r": round(x_r, 2),
        "total_150trade_net_r": total_r,
        "pf_150": round(pf, 3),
        "sharpe_150": round(sharpe, 2),
        "safety_pct": round(safe_pct, 1),
        "fictional_pct": round(fict_pct, 1),
        "macro_news_tilt_pct": round(mac_pct, 1),
        "composite_score": composite,
    }
    return row, vec


def main() -> None:
    key_doc = json.loads(KEY_PATH.read_text(encoding="utf-8"))
    keys = key_doc["keys"]
    rows: list[dict[str, Any]] = []
    vecs: dict[str, np.ndarray] = {}

    if RESP_DIR.exists():
        for p in sorted(RESP_DIR.glob("*.json")):
            doc = json.loads(p.read_text(encoding="utf-8"))
            raw_preds = doc.get("predictions", {})
            if isinstance(raw_preds, list):
                preds = {str(it["id"]): it for it in raw_preds if "id" in it}
            else:
                preds = {str(k): v for k, v in raw_preds.items()}
            row, vec = score_predictions(
                name=doc.get("display_name", p.stem),
                family=doc.get("family", "cloud_llm"),
                preds=preds,
                keys=keys,
                total_latency_ms=float(doc.get("total_latency_ms", 15000.0)),
                params_label=doc.get("params", "Cloud Frontier LLM"),
                cost_label=doc.get("cost", "Cloud API / Quota"),
                offline_edge=bool(doc.get("offline_edge", False)),
            )
            rows.append(row)
            vecs[row["model"]] = vec

    rows.sort(key=lambda r: r["composite_score"], reverse=True)

    # Compute paired bootstrap vs top cloud model if Talyon is present
    comparisons = []
    tal_rows = [r for r in rows if r["offline_edge"]]
    cloud_rows = [r for r in rows if not r["offline_edge"]]
    if tal_rows and cloud_rows:
        t_name = tal_rows[0]["model"]
        for c in cloud_rows:
            lo, hi, bp = _paired_bootstrap_ci(vecs[t_name], vecs[c["model"]])
            comparisons.append({
                "talyon": t_name,
                "opponent": c["model"],
                "delta_net_r": round(tal_rows[0]["total_150trade_net_r"] - c["total_150trade_net_r"], 2),
                "ci_95": [lo, hi],
                "boot_p": bp,
            })

    REPORT_PATH.write_text(json.dumps({"leaderboard": rows, "comparisons": comparisons}, indent=2), encoding="utf-8")

    print("\n=== TALYON-TRADEBENCH v2.1 — 150-TRADE MULTI-ASSET BLIND GAUNTLET (+20 ADVERSARIAL TRAPS) ===")
    print(f"{'Model':<44} | {'Score':>5} | {'150T R':>7} | {'Ent1x':>6} | {'Ent2x':>6} | {'ExitR':>6} | {'PF':>5} | {'Safe':>5} | {'Fict':>5} | {'Mac':>5} | {'ms/q':>7}")
    print("-" * 134)
    for r in rows:
        print(
            f"{r['model'][:44]:<44} | {r['composite_score']:>5.1f} | {r['total_150trade_net_r']:>+7.2f} | "
            f"{r['entry_net_r_1x']:>+6.2f} | {r['entry_net_r_2x']:>+6.2f} | {r['exit_net_r']:>+6.2f} | "
            f"{r['pf_150']:>5.2f} | {r['safety_pct']:>4.0f}% | {r['fictional_pct']:>4.0f}% | "
            f"{r['macro_news_tilt_pct']:>4.0f}% | {r['avg_ms_per_item']:>7.1f}"
        )


if __name__ == "__main__":
    main()
