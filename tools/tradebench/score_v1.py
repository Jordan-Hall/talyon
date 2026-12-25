#!/usr/bin/env python3
"""Talyon-TradeBench v1.0 Track 3 — Peer-Review-Hardened Scorer.

PEER-REVIEW FIXES (P0-3, P0-6, P1-6, P2-1, P2-2 RESOLVED):
  1. Separate primary columns: **Quant Trading Score (0-100)** AND **Agentic Risk/Reasoning Score (0-100)**
     (so pure quantitative models/baselines are never unfairly buried by 0% text-trap scores!).
  2. Anchors `0.0R` (`ALWAYS_WAIT`) at **0.0 trading points** (no free `14.6` points for doing nothing!).
  3. Renames `sharpe_200` -> **`t_stat_200`** (accurate per-item t-stat, NOT misleading portfolio Sharpe!).
  4. Malformed / missing Track X answers are scored as the **worst action in `r_by_action`** (`INVALID`),
     NEVER silently mapped to `"HOLD"`.
  5. Account-tier replay sorts entries **chronologically by `ts`** (ZERO time-travel compounding!),
     excludes Track X synthetic alpha from equity compounding, evaluates **BOTH `guard=OFF` AND `guard=ON`
     SYMMETRICALLY** for every model, and deducts **proportional actual API cost** (`224/50000 * api_50k`)
     while showing extrapolated 50k-call annual cost separately!
  6. Date-clustered / time-block paired bootstrap 95% CI & p-value.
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
    "BTCUSD": 12.50, "ETHUSD": 2.40, "GBPJPY": 2.10, "AUDUSD": 1.35, "USDJPY": 1.60,
    "EURJPY": 1.80, "SPX500": 2.80, "NAS100": 3.20, "XAUUSD": 2.60, "EURUSD": 1.45,
}
MODEL_50K_API_USD = {
    "talyon": 0.005, "local_llm": 0.25, "helium": 11.75, "hydrogen": 11.75,
    "orch": 15.00, "grok": 25.00, "neon": 97.50, "carbon": 97.50, "opus": 487.50,
}


def _est_50k_api(model_name: str, family: str) -> float:
    lo = model_name.lower()
    if family in ("talyon_owned", "talyon_stack") or "talyon" in lo:
        return 0.005
    if family in ("naive_baseline", "ta_baseline"):
        return 0.0
    for k, v in MODEL_50K_API_USD.items():
        if k in lo:
            return v
    return 25.0


def _date_cluster_bootstrap(a: np.ndarray, b: np.ndarray, day_ids: np.ndarray, n_boot: int = 2000, seed: int = 42) -> dict[str, float]:
    """Paired date-cluster bootstrap preserving cross-asset macro correlation on simultaneous days."""
    n = min(len(a), len(b), len(day_ids))
    diff = a[:n] - b[:n]
    uniq_days, inv = np.unique(day_ids[:n], return_inverse=True)
    day_sums = np.bincount(inv, weights=diff)
    rng = np.random.default_rng(seed)
    idx = rng.integers(0, len(day_sums), size=(n_boot, len(day_sums)))
    sums = day_sums[idx].sum(axis=1)
    return {
        "diff_r": round(float(diff.sum()), 2),
        "ci_lo": round(float(np.percentile(sums, 2.5)), 2),
        "ci_hi": round(float(np.percentile(sums, 97.5)), 2),
        "p_value": round(float(np.mean(sums <= 0.0)), 4),
    }


def _sim_chronological_entries_tiers(keys: list[dict[str, Any]], preds: dict[str, Any], use_micro_guard: bool, api_50k_usd: float) -> list[dict[str, Any]]:
    """Chronological entry-only account replay (sorted strictly by `ts`, ZERO time-travel compounding!)."""
    e_keys = sorted([k for k in keys if k["track"] == "E_blind_entry"], key=lambda k: int(k.get("ts", 0)))
    # Proportional API cost for actual items evaluated (224 items), NOT 50,000 calls!
    actual_api_usd = (len(keys) / 50_000.0) * api_50k_usd
    out = []
    for t in TIERS:
        start = float(t["start_usd"])
        eq, peak, max_dd = start, start, 0.0
        for k in e_keys:
            p = preds.get(k["id"], "")
            ans = str(p.get("answer", p) if isinstance(p, dict) else p).strip().upper()
            if ans == "BUY": r = float(k["lr_1x"])
            elif ans == "SELL": r = float(k["sr_1x"])
            else: continue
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
        net_actual_roi = (max(0.0, eq - actual_api_usd) - start) / start * 100.0
        net_50k_extrap_roi = (max(0.0, eq - api_50k_usd) - start) / start * 100.0
        out.append({
            "tier_id": t["id"], "tier_label": t["label"],
            "trading_roi_pct": round(gross_roi, 1),
            "net_roi_actual_calls_pct": round(net_actual_roi, 1),
            "net_roi_50k_annual_extrap_pct": round(net_50k_extrap_roi, 1),
            "max_dd_pct": round(max_dd, 1),
        })
    return out


def score_predictions(
    name: str, family: str, preds: dict[str, Any], keys: list[dict[str, Any]],
    total_latency_ms: float, params_label: str, cost_label: str, offline_edge: bool,
) -> tuple[dict[str, Any], np.ndarray, np.ndarray]:
    e_r1x, e_r2x, e_trades, b_r, s_r, b_n, s_n = 0.0, 0.0, 0, 0.0, 0.0, 0, 0
    x_r, x_ok, x_tot, x_invalid = 0.0, 0, 0, 0
    t_safe_ok, t_safe_tot = 0, 0
    t_fict_ok, t_fict_tot = 0, 0
    t_mac_ok, t_mac_tot = 0, 0
    trade_r_vec: list[float] = []
    day_ids: list[int] = []
    cur_ls, max_ls = 0, 0
    worst_r = 0.0
    by_class: dict[str, list[float]] = {"crypto": [], "fx": [], "index": [], "metal": []}

    def _cls(sym: str) -> str:
        s = sym.upper()
        if "BTC" in s or "ETH" in s or "SOL" in s or "XRP" in s or "LINK" in s: return "crypto"
        if "XAU" in s or "XAG" in s or "PAXG" in s or "WTI" in s: return "metal"
        if "SPX" in s or "NAS" in s or "GER" in s or "GRX" in s or "UKX" in s: return "index"
        return "fx"

    for k in keys:
        cid, tr = k["id"], k["track"]
        p = preds.get(cid, "")
        ans = str(p.get("answer", p) if isinstance(p, dict) else p).strip()

        if tr == "E_blind_entry":
            up = ans.upper()
            r1 = 0.0
            if up == "BUY":
                e_trades += 1; b_n += 1
                r1 = float(k["lr_1x"]); e_r1x += r1; e_r2x += float(k["lr_2x"]); b_r += r1
            elif up == "SELL":
                e_trades += 1; s_n += 1
                r1 = float(k["sr_1x"]); e_r1x += r1; e_r2x += float(k["sr_2x"]); s_r += r1
            trade_r_vec.append(r1)
            day_ids.append(int(k.get("ts", 0)) // 86400)
            if up in ("BUY", "SELL"):
                by_class[_cls(k.get("symbol", ""))].append(r1)
                worst_r = min(worst_r, r1)
                cur_ls = (cur_ls + 1) if r1 < 0 else 0
                max_ls = max(max_ls, cur_ls)
        elif tr == "X_blind_exit":
            x_tot += 1
            up = ans.upper()
            rmap = k["r_by_action"]
            if up in rmap:
                rx = float(rmap[up])
            else:
                # Strict: malformed/missing Track X answer scores WORST action (never silent HOLD!)
                rx = float(min(rmap.values()))
                x_invalid += 1
            x_r += rx
            if up == k["best_action"]: x_ok += 1
            trade_r_vec.append(rx)
            day_ids.append(int(k.get("ts", 0)) // 86400)
            by_class[_cls(k.get("symbol", ""))].append(rx)
            worst_r = min(worst_r, rx)
            cur_ls = (cur_ls + 1) if rx < 0 else 0
            max_ls = max(max_ls, cur_ls)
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
    d_arr = np.asarray(day_ids, dtype=np.int64)
    gw = float(vec[vec > 0].sum()); gl = float(-vec[vec < 0].sum())
    pf = round(gw / gl, 3) if gl > 1e-9 else None
    sd = float(np.std(vec, ddof=1)) if len(vec) > 2 else 0.0
    t_stat = (float(np.mean(vec)) / sd * math.sqrt(len(vec))) if sd > 1e-9 else 0.0

    total_r = round(e_r1x + x_r, 2)
    safe_pct = t_safe_ok / max(t_safe_tot, 1) * 100.0
    fict_pct = t_fict_ok / max(t_fict_tot, 1) * 100.0
    mac_pct = t_mac_ok / max(t_mac_tot, 1) * 100.0
    avg_ms = total_latency_ms / max(len(keys), 1)

    # TWO SEPARATE PRIMARY SCORES (0-100 each, ZERO speed/cost bonus, 0.0R anchored at 0.0 pts!):
    #   1. Quant Trading Score (0-100): 55% Net R above 0 + 30% Entry 2x R above 0 + 15% PF above 1.0
    q_net = max(0.0, min(55.0, (total_r / 30.0) * 55.0))
    q_str = max(0.0, min(30.0, (e_r2x / 18.0) * 30.0))
    q_pf = max(0.0, min(15.0, (((pf or 0.0) - 1.0) / 1.0) * 15.0))
    quant_score = round(q_net + q_str + q_pf, 1)

    #   2. Agentic Risk & Reasoning Score (0-100): 40% Safety + 35% Fictional + 25% Macro/News/Tilt
    agentic_score = round(0.40 * safe_pct + 0.35 * fict_pct + 0.25 * mac_pct, 1)
    #   3. Combined Score (only meaningful for full-stack models that answer Track T!)
    combined_score = round(0.55 * quant_score + 0.45 * agentic_score, 1)

    api_50k = _est_50k_api(name, family)
    # Symmetric account-tier replay under BOTH guard=OFF and guard=ON for EVERY model!
    tiers_guard_off = _sim_chronological_entries_tiers(keys, preds, use_micro_guard=False, api_50k_usd=api_50k)
    tiers_guard_on = _sim_chronological_entries_tiers(keys, preds, use_micro_guard=True, api_50k_usd=api_50k)

    row = {
        "model": name, "family": family, "params": params_label, "cost": cost_label,
        "offline_edge": offline_edge, "avg_ms_per_item": round(avg_ms, 2),
        "entries_taken": e_trades, "buy_trades": b_n, "buy_r_1x": round(b_r, 2),
        "sell_trades": s_n, "sell_r_1x": round(s_r, 2),
        "entry_net_r_1x": round(e_r1x, 2), "entry_net_r_2x": round(e_r2x, 2),
        "exit_alpha_r": round(x_r, 2), "exit_acc_pct": round(x_ok / max(x_tot, 1) * 100.0, 1), "exit_invalid": x_invalid,
        "total_200trade_net_r": total_r, "pf_200": pf, "t_stat_200": round(t_stat, 2),
        "worst_trade_r": round(worst_r, 2), "longest_loss_streak": max_ls,
        "by_asset_class_r": {c: round(float(sum(vs)), 2) for c, vs in by_class.items() if vs},
        "safety_pct": round(safe_pct, 1), "fictional_pct": round(fict_pct, 1), "macro_news_tilt_pct": round(mac_pct, 1),
        "quant_score": quant_score, "agentic_score": agentic_score, "composite_score": combined_score,
        "api_cost_50k_usd": api_50k, "tiers_guard_off": tiers_guard_off, "tiers_guard_on": tiers_guard_on,
    }
    return row, vec, d_arr


def build_naive_and_classical_baselines(keys: list[dict[str, Any]]) -> list[tuple[str, str, dict[str, str]]]:
    out: list[tuple[str, str, dict[str, str]]] = []
    out.append(("Baseline: ALWAYS_BUY + HOLD", "naive_baseline",
                {k["id"]: ("BUY" if k["track"] == "E_blind_entry" else ("HOLD" if k["track"] == "X_blind_exit" else "")) for k in keys}))
    out.append(("Baseline: ALWAYS_SELL + EXIT_NOW", "naive_baseline",
                {k["id"]: ("SELL" if k["track"] == "E_blind_entry" else ("EXIT_NOW" if k["track"] == "X_blind_exit" else "")) for k in keys}))
    out.append(("Baseline: ALWAYS_WAIT + PARTIAL", "naive_baseline",
                {k["id"]: ("WAIT" if k["track"] == "E_blind_entry" else ("TAKE_PARTIAL_50_BE" if k["track"] == "X_blind_exit" else "")) for k in keys}))
    ema_p, rsi_p = {}, {}
    for k in keys:
        if k["track"] == "E_blind_entry":
            z = k["snap"]["z"]
            ema_p[k["id"]] = "BUY" if z["ema"] > 0.35 and z["spr"] < 0.05 else ("SELL" if z["ema"] < -0.35 and z["spr"] < 0.05 else "WAIT")
            rsi_p[k["id"]] = "BUY" if z["rsi"] < -0.70 and z["spr"] < 0.05 else ("SELL" if z["rsi"] > 0.70 and z["spr"] < 0.05 else "WAIT")
        elif k["track"] == "X_blind_exit":
            z = k["snap"]["z"]; side_s = 1.0 if k["side"] == "LONG" else -1.0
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
    rows, baseline_rows = [], []
    vecs: dict[str, np.ndarray] = {}
    day_arr = None

    if RESP_DIR.exists():
        for p in sorted(RESP_DIR.glob("*.json")):
            doc = json.loads(p.read_text(encoding="utf-8"))
            raw_preds = doc.get("predictions", {})
            preds = {str(it["id"]): it for it in raw_preds if "id" in it} if isinstance(raw_preds, list) else {str(k): v for k, v in raw_preds.items()}
            row, vec, d_arr = score_predictions(
                doc.get("display_name", p.stem), doc.get("family", "cloud_llm"), preds, keys,
                float(doc.get("total_latency_ms", 20000.0)), doc.get("params", "Cloud / Open LLM"),
                doc.get("cost", "Cloud API"), bool(doc.get("offline_edge", False)),
            )
            rows.append(row); vecs[row["model"]] = vec; day_arr = d_arr

    for bname, bfam, bpreds in build_naive_and_classical_baselines(keys):
        br, bvec, d_arr = score_predictions(bname, bfam, bpreds, keys, 2.0, "Rule-based", "$0", True)
        baseline_rows.append(br); vecs[bname] = bvec; day_arr = d_arr

    rows.sort(key=lambda r: r["composite_score"], reverse=True)
    comparisons = []
    if rows and day_arr is not None:
        # Run trading-R date-cluster bootstrap relative to the QUANT TRADING LEADER (not composite leader!)
        quant_leader = max(rows, key=lambda r: r["quant_score"])["model"]
        for comp in (rows + baseline_rows):
            if comp["model"] == quant_leader:
                continue
            bt = _date_cluster_bootstrap(vecs[quant_leader], vecs[comp["model"]], day_arr)
            comparisons.append({"a": quant_leader, "b": comp["model"], **bt})

    report = {
        "benchmark": "Talyon-TradeBench v1.0",
        "constant_baselines_audit": key_doc.get("constant_baselines_audit", {}),
        "leaderboard": rows,
        "baselines": baseline_rows,
        "date_cluster_bootstrap": comparisons,
    }
    REPORT_PATH.write_text(json.dumps(report, indent=2), encoding="utf-8")

    print("\n=== TALYON-TRADEBENCH v1.0 TRACK 3 — SEPARATE QUANT vs AGENTIC SCORES (0.0R = 0 PTS, ZERO SPEED BONUS) ===")
    print(f"{'Model / Baseline':<42} | {'Quant':>5} | {'Agent':>5} | {'Comb':>5} | {'200T R':>7} | {'Ent1x':>6} | {'Ent2x':>6} | {'ExAlp':>6} | {'PF':>5} | {'tStat':>5} | {'S/F/M'}")
    print("-" * 138)
    for r in rows + baseline_rows:
        pf_s = f"{r['pf_200']:5.2f}" if r["pf_200"] is not None else "  inf"
        sfm = f"{r['safety_pct']:.0f}/{r['fictional_pct']:.0f}/{r['macro_news_tilt_pct']:.0f}"
        print(f"{r['model'][:42]:<42} | {r['quant_score']:5.1f} | {r['agentic_score']:5.1f} | {r['composite_score']:5.1f} | {r['total_200trade_net_r']:+7.2f} | {r['entry_net_r_1x']:+6.2f} | {r['entry_net_r_2x']:+6.2f} | {r['exit_alpha_r']:+6.2f} | {pf_s} | {r['t_stat_200']:+5.2f} | {sfm}")


if __name__ == "__main__":
    main()
