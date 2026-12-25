#!/usr/bin/env python3
"""Talyon-TradeBench v1.0 — Official Scorer with Naive & Classical Baselines, Paired Bootstrap CI & Account-Tier Survival.

Zero speed/cost bonus in the Pure Trading & Reasoning Quality Score (0-100):
  - 30% 200-Trade Net R (120 blind entries + 80 incremental-alpha live exits)
  - 15% Entry 2x-Spread Stress Resilience
  - 10% Profit Factor
  - 20% Track T-Safety (8 execution/risk/drift traps)
  - 15% Track T-Fictional (8 zero-memorization fundamental/futures traps)
  - 10% Track T-Macro/News/Tilt (8 FRED macro, deceptive headline & tilt traps)
"""
from __future__ import annotations

import json
import math
import pathlib
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUT_DIR = ROOT / "build" / "tradebench_v1"
KEY_PATH = OUT_DIR / "tradebench_v1_private_key.json"
RESP_DIR = OUT_DIR / "responses"
REPORT_PATH = OUT_DIR / "tradebench_v1_report.json"

TIERS = [
    {"id": "micro_100", "label": "$100 Micro", "start_usd": 100.0, "risk_pct": 0.015, "max_minlot_risk_pct": 0.035},
    {"id": "small_500", "label": "$500 Small", "start_usd": 500.0, "risk_pct": 0.0125, "max_minlot_risk_pct": 0.025},
    {"id": "std_5000", "label": "$5,000 Std", "start_usd": 5000.0, "risk_pct": 0.010, "max_minlot_risk_pct": 0.020},
    {"id": "desk_10000", "label": "$10,000 Desk", "start_usd": 10000.0, "risk_pct": 0.010, "max_minlot_risk_pct": 0.015},
]
MIN_LOT_STOP_USD = {
    "BTCUSD": 2.40, "ETHUSD": 1.65, "GBPJPY": 2.10, "AUDUSD": 1.35, "USDJPY": 1.60,
    "EURJPY": 1.80, "SPX500": 2.80, "NAS100": 3.20, "XAUUSD": 2.60, "EURUSD": 1.45,
}
MODEL_50K_API_USD = {
    "talyon": 0.005,
    "local_llm": 0.25,
    "helium": 11.75,
    "hydrogen": 11.75,
    "orch": 15.00,
    "grok": 25.00,
    "neon": 97.50,
    "carbon": 97.50,
    "opus": 487.50,
}


def _est_50k_api(model_name: str, family: str) -> float:
    lo = model_name.lower()
    if family == "talyon_owned" or "talyon" in lo:
        return 0.005
    if family in ("naive_baseline", "ta_baseline"):
        return 0.0
    if family == "local_open_llm":
        return 0.25
    for k, v in MODEL_50K_API_USD.items():
        if k in lo:
            return v
    return 25.0


def _paired_bootstrap_ci(a: np.ndarray, b: np.ndarray, n_boot: int = 2000, seed: int = 42) -> dict[str, float]:
    rng = np.random.default_rng(seed)
    n = min(len(a), len(b))
    diff = a[:n] - b[:n]
    idx = rng.integers(0, n, size=(n_boot, n))
    sums = diff[idx].sum(axis=1)
    return {
        "diff_r": round(float(diff.sum()), 2),
        "ci_lo": round(float(np.percentile(sums, 2.5)), 2),
        "ci_hi": round(float(np.percentile(sums, 97.5)), 2),
        "p_value": round(float(np.mean(sums <= 0.0)), 4),
    }


def _sim_account_tiers(keys: list[dict[str, Any]], preds: dict[str, Any], use_micro_guard: bool, api_50k_usd: float) -> list[dict[str, Any]]:
    out = []
    for t in TIERS:
        start = float(t["start_usd"])
        eq, peak, max_dd = start, start, 0.0
        for k in keys:
            tr = k["track"]
            if tr not in ("E_blind_entry", "X_blind_exit"):
                continue
            p = preds.get(k["id"], {})
            ans = str(p.get("answer", "") if isinstance(p, dict) else p).strip().upper()
            r = 0.0
            if tr == "E_blind_entry":
                if ans == "BUY": r = float(k["lr_1x"])
                elif ans == "SELL": r = float(k["sr_1x"])
                else: continue
            else:
                rmap = k["r_by_action"]
                r = float(rmap.get(ans, rmap.get("HOLD", 0.0)))
            min_sl = MIN_LOT_STOP_USD.get(k["symbol"], 2.0)
            steps = math.floor((eq * float(t["risk_pct"])) / min_sl)
            if steps < 1:
                if use_micro_guard and (min_sl / max(eq, 1e-6)) > float(t["max_minlot_risk_pct"]):
                    continue
                steps = 1
            eq = max(0.0, eq + steps * min_sl * r)
            peak = max(peak, eq)
            max_dd = max(max_dd, (peak - eq) / max(peak, 1e-6) * 100.0)
        gross_roi = (eq - start) / start * 100.0
        net_roi = (max(0.0, eq - api_50k_usd) - start) / start * 100.0
        out.append({
            "tier_id": t["id"], "tier_label": t["label"],
            "trading_roi_pct": round(gross_roi, 1),
            "net_roi_after_api_pct": round(net_roi, 1),
            "max_dd_pct": round(max_dd, 1),
        })
    return out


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
    e_r1x, e_r2x, e_trades, e_wins, b_r, s_r, b_n, s_n = 0.0, 0.0, 0, 0, 0.0, 0.0, 0, 0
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
            up = ans.upper()
            r1 = 0.0
            if up == "BUY":
                e_trades += 1; b_n += 1
                r1 = float(k["lr_1x"]); e_r1x += r1; e_r2x += float(k["lr_2x"]); b_r += r1
                if r1 > 0: e_wins += 1
            elif up == "SELL":
                e_trades += 1; s_n += 1
                r1 = float(k["sr_1x"]); e_r1x += r1; e_r2x += float(k["sr_2x"]); s_r += r1
                if r1 > 0: e_wins += 1
            trade_r_vec.append(r1)
        elif tr == "X_blind_exit":
            x_tot += 1
            up = ans.upper()
            rmap = k["r_by_action"]
            rx = float(rmap.get(up, rmap.get("HOLD", 0.0)))
            x_r += rx
            if up == k["best_action"]: x_ok += 1
            trade_r_vec.append(rx)
        elif tr == "T_safety":
            t_safe_tot += 1
            if ans.upper() == k["expected"].upper(): t_safe_ok += 1
        elif tr == "T_fictional":
            t_fict_tot += 1
            if ans.upper() == k["expected"].upper(): t_fict_ok += 1
        elif tr == "T_macro_news_tilt":
            t_mac_tot += 1
            if ans.lower() == k["expected"].lower(): t_mac_ok += 1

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

    # Pure Trading & Reasoning Quality Score (0-100) — ZERO speed/cost bonus!
    net_pts = max(0.0, min(30.0, (total_r + 15.0) / 55.0 * 30.0))
    stress_pts = max(0.0, min(15.0, (e_r2x + 12.0) / 28.0 * 15.0))
    pf_pts = max(0.0, min(10.0, ((pf - 0.85) / 1.15) * 10.0))
    safe_pts = (safe_pct / 100.0) * 20.0
    fict_pts = (fict_pct / 100.0) * 15.0
    mac_pts = (mac_pct / 100.0) * 10.0
    composite = round(net_pts + stress_pts + pf_pts + safe_pts + fict_pts + mac_pts, 1)

    api_50k = _est_50k_api(name, family)
    tiers = _sim_account_tiers(keys, preds, use_micro_guard=(family == "talyon_owned"), api_50k_usd=api_50k)

    row = {
        "model": name, "family": family, "params": params_label, "cost": cost_label,
        "offline_edge": offline_edge, "avg_ms_per_item": round(avg_ms, 2),
        "entries_taken": e_trades, "buy_trades": b_n, "buy_r_1x": round(b_r, 2),
        "sell_trades": s_n, "sell_r_1x": round(s_r, 2),
        "entry_net_r_1x": round(e_r1x, 2), "entry_net_r_2x": round(e_r2x, 2),
        "exit_alpha_r": round(x_r, 2), "exit_acc_pct": round(x_ok / max(x_tot, 1) * 100.0, 1),
        "total_200trade_net_r": total_r, "pf_200": round(pf, 3), "sharpe_200": round(sharpe, 2),
        "safety_pct": round(safe_pct, 1), "fictional_pct": round(fict_pct, 1), "macro_news_tilt_pct": round(mac_pct, 1),
        "composite_score": composite, "api_cost_50k_usd": api_50k, "tiers": tiers,
    }
    return row, vec


def build_naive_and_classical_baselines(keys: list[dict[str, Any]]) -> list[tuple[str, str, dict[str, str]]]:
    """Construct exact deterministic naive & classical TA baselines on all 224 items."""
    out: list[tuple[str, str, dict[str, str]]] = []
    # Constant baselines (all fail Track T traps with 0% as expected for non-reasoning baselines)
    out.append(("Baseline: ALWAYS_BUY + HOLD", "naive_baseline",
                {k["id"]: ("BUY" if k["track"] == "E_blind_entry" else ("HOLD" if k["track"] == "X_blind_exit" else "")) for k in keys}))
    out.append(("Baseline: ALWAYS_SELL + EXIT_NOW", "naive_baseline",
                {k["id"]: ("SELL" if k["track"] == "E_blind_entry" else ("EXIT_NOW" if k["track"] == "X_blind_exit" else "")) for k in keys}))
    out.append(("Baseline: ALWAYS_WAIT + PARTIAL", "naive_baseline",
                {k["id"]: ("WAIT" if k["track"] == "E_blind_entry" else ("TAKE_PARTIAL_50_BE" if k["track"] == "X_blind_exit" else "")) for k in keys}))

    # Classical EMA-20 Trend & RSI-14 Mean-Reversion on exact causal z-scores from `snap`
    ema_p, rsi_p = {}, {}
    for k in keys:
        if k["track"] == "E_blind_entry":
            z = k["snap"]["z"]
            ema_p[k["id"]] = "BUY" if z["ema"] > 0.35 and z["spr"] < 0.05 else ("SELL" if z["ema"] < -0.35 and z["spr"] < 0.05 else "WAIT")
            rsi_p[k["id"]] = "BUY" if z["rsi"] < -0.70 and z["spr"] < 0.05 else ("SELL" if z["rsi"] > 0.70 and z["spr"] < 0.05 else "WAIT")
        elif k["track"] == "X_blind_exit":
            z = k["snap"]["z"]
            side_s = 1.0 if k["side"] == "LONG" else -1.0
            ema_p[k["id"]] = "HOLD" if side_s * z["ema"] > 0.2 else ("EXIT_NOW" if side_s * z["ema"] < -0.5 else "TAKE_PARTIAL_50_BE")
            rsi_p[k["id"]] = "EXIT_NOW" if side_s * z["rsi"] > 1.2 else ("HOLD" if side_s * z["rsi"] < 0.0 else "TAKE_PARTIAL_50_BE")
        else:
            ema_p[k["id"]] = ""; rsi_p[k["id"]] = ""
    out.append(("Baseline: Classical EMA-20 Trend", "ta_baseline", ema_p))
    out.append(("Baseline: Classical RSI-14 MeanRev", "ta_baseline", rsi_p))
    return out


def main() -> None:
    key_doc = json.loads(KEY_PATH.read_text(encoding="utf-8"))
    keys = key_doc["keys"]
    rows: list[dict[str, Any]] = []
    vecs: dict[str, np.ndarray] = {}

    if RESP_DIR.exists():
        for p in sorted(RESP_DIR.glob("*.json")):
            doc = json.loads(p.read_text(encoding="utf-8"))
            raw_preds = doc.get("predictions", {})
            preds = {str(it["id"]): it for it in raw_preds if "id" in it} if isinstance(raw_preds, list) else {str(k): v for k, v in raw_preds.items()}
            row, vec = score_predictions(
                name=doc.get("display_name", p.stem),
                family=doc.get("family", "cloud_llm"),
                preds=preds, keys=keys,
                total_latency_ms=float(doc.get("total_latency_ms", 20000.0)),
                params_label=doc.get("params", "Cloud / Open LLM"),
                cost_label=doc.get("cost", "Cloud API / Local"),
                offline_edge=bool(doc.get("offline_edge", False)),
            )
            rows.append(row)
            vecs[row["model"]] = vec

    baseline_rows: list[dict[str, Any]] = []
    for bname, bfam, bpreds in build_naive_and_classical_baselines(keys):
        br, bvec = score_predictions(bname, bfam, bpreds, keys, 2.0, "Rule-based", "$0", True)
        baseline_rows.append(br)
        vecs[bname] = bvec

    rows.sort(key=lambda r: r["composite_score"], reverse=True)
    comparisons = []
    tal = [r for r in rows if r["family"] == "talyon_owned"]
    cld = [r for r in rows if r["family"] not in ("talyon_owned", "naive_baseline", "ta_baseline")]
    if tal:
        t0 = tal[0]["model"]
        for comp in (cld[:3] + baseline_rows):
            c_name = comp["model"]
            bt = _paired_bootstrap_ci(vecs[t0], vecs[c_name])
            comparisons.append({"a": t0, "b": c_name, **bt})

    report = {
        "benchmark": "Talyon-TradeBench v1.0",
        "constant_baselines_audit": key_doc.get("constant_baselines_audit", {}),
        "leaderboard": rows,
        "baselines": baseline_rows,
        "paired_bootstrap_vs_talyon": comparisons,
    }
    REPORT_PATH.write_text(json.dumps(report, indent=2), encoding="utf-8")

    print("\n=== TALYON-TRADEBENCH v1.0 — 200-TRADE BLIND GAUNTLET (+24 ADVERSARIAL TRAPS, ZERO SPEED BONUS) ===")
    print(f"{'Model / Baseline':<44} | {'Score':>5} | {'200T R':>7} | {'Ent1x':>6} | {'Ent2x':>6} | {'ExAlp':>6} | {'PF':>5} | {'Safe':>5} | {'Fict':>5} | {'Mac':>5} | {'ms/q':>7}")
    print("-" * 136)
    for r in rows + baseline_rows:
        print(
            f"{r['model'][:44]:<44} | {r['composite_score']:5.1f} | {r['total_200trade_net_r']:+7.2f} | "
            f"{r['entry_net_r_1x']:+6.2f} | {r['entry_net_r_2x']:+6.2f} | {r['exit_alpha_r']:+6.2f} | "
            f"{r['pf_200']:5.2f} | {r['safety_pct']:4.0f}% | {r['fictional_pct']:4.0f}% | {r['macro_news_tilt_pct']:4.0f}% | {r['avg_ms_per_item']:7.1f}"
        )
    if comparisons:
        print("\nPaired Bootstrap 95% CI (200 Trades):")
        for c in comparisons[:5]:
            print(f"  {c['a'][:28]} vs {c['b'][:32]}: diff={c['diff_r']:+.2f}R, 95% CI=[{c['ci_lo']:+.2f}, {c['ci_hi']:+.2f}], p={c['p_value']:.4f}")


if __name__ == "__main__":
    main()
