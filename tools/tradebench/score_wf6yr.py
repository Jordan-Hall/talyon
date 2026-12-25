#!/usr/bin/env python3
"""Score Track 4 — 6-Year Bar-by-Bar Walk-Forward (2021-2026, 300 Unseen Bars) SYMMETRICALLY across
ALL models (Talyon, all 6 Google Gemini models, arbitrary external submissions, and naive/classical baselines).

PEER-REVIEW HARDENED (P0-3 HELIUM RESOLVED):
  - Evaluates EVERY model under identical symmetric settings (`guard_off` AND `guard_on`, NO exclusive
    post-hoc spread gate for Talyon!).
  - Safe dict-or-string answer normalization (never corrupts `{"answer":"BUY"}`).
  - Selects highest-scoring active model explicitly as bootstrap reference + Stationary Block Bootstrap
    + Exact Bailey & Lopez de Prado (2014) Deflated Sharpe Ratio (DSR)!
"""
from __future__ import annotations

import json
import math
import pathlib
import sys
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))

import train_nexus_v92_30yr_gpu as seq_eng  # noqa: E402

OUT_DIR = ROOT / "build" / "tradebench_wf6yr"
KEY_PATH = OUT_DIR / "wf6yr_private_key.json"
RESP_DIR = OUT_DIR / "responses"
REPORT_PATH = OUT_DIR / "wf6yr_report.json"

TIERS = [
    {"id": "micro_100", "label": "$100 Micro", "start_usd": 100.0, "risk_pct": 0.015, "max_minlot_risk_pct": 0.035},
    {"id": "small_500", "label": "$500 Small", "start_usd": 500.0, "risk_pct": 0.0125, "max_minlot_risk_pct": 0.025},
    {"id": "std_5000", "label": "$5,000 Std", "start_usd": 5000.0, "risk_pct": 0.010, "max_minlot_risk_pct": 0.020},
    {"id": "desk_10000", "label": "$10,000 Desk", "start_usd": 10000.0, "risk_pct": 0.010, "max_minlot_risk_pct": 0.015},
]
MIN_LOT_STOP_USD = {"BTCUSD": 12.50, "ETHUSD": 5.20, "GBPJPY": 3.40, "SPX500": 3.20}


def _norm_ans(v: Any) -> str:
    if isinstance(v, dict):
        return str(v.get("answer", "WAIT")).strip().upper()
    return str(v).strip().upper()


def _sim_tiers(keys: list[dict[str, Any]], action_map: dict[str, str], use_micro_guard: bool, api_50k_usd: float) -> list[dict[str, Any]]:
    actual_api = (len(keys) / 50_000.0) * api_50k_usd
    out = []
    for t in TIERS:
        start = float(t["start_usd"])
        eq, peak, max_dd, blown = start, start, 0.0, False
        for k in keys:
            a = action_map.get(k["id"], "WAIT")
            if a == "BUY": r = float(k["lr_1x"])
            elif a == "SELL": r = float(k["sr_1x"])
            else: continue
            min_sl = MIN_LOT_STOP_USD.get(k["symbol"], 3.0)
            steps = math.floor((eq * float(t["risk_pct"])) / min_sl)
            if steps < 1:
                if use_micro_guard and (min_sl / max(eq, 1e-6)) > float(t["max_minlot_risk_pct"]):
                    continue
                steps = 1
            eq = max(0.0, eq + steps * min_sl * r)
            peak = max(peak, eq)
            max_dd = max(max_dd, (peak - eq) / max(peak, 1e-6) * 100.0)
            if eq <= start * 0.50:
                blown = True
        gross_roi = (eq - start) / start * 100.0
        net_actual = (max(0.0, eq - actual_api) - start) / start * 100.0
        net_6yr_extrap = (max(0.0, eq - api_50k_usd * 6.0) - start) / start * 100.0
        out.append({
            "tier_id": t["id"], "tier_label": t["label"],
            "gross_roi_pct": round(gross_roi, 1),
            "net_roi_actual_calls_pct": round(net_actual, 1),
            "net_roi_after_6yr_api_pct": round(net_6yr_extrap, 1),
            "max_dd_pct": round(max_dd, 1),
            "survived_gross": not blown and max_dd < 50.0,
        })
    return out


def eval_series(name: str, keys: list[dict[str, Any]], action_map: dict[str, str], api_50k_usd: float) -> dict[str, Any]:
    r1_list, r2_list, br_list, sr_list = [], [], [], []
    yr_nets: dict[int, float] = {y: 0.0 for y in (2021, 2022, 2023, 2024, 2025, 2026)}
    full_vec = np.zeros(len(keys), dtype=np.float64)
    for idx, k in enumerate(keys):
        a = action_map.get(k["id"], "WAIT")
        if a == "BUY":
            r1, r2 = float(k["lr_1x"]), float(k["lr_2x"]); br_list.append(r1)
        elif a == "SELL":
            r1, r2 = float(k["sr_1x"]), float(k["sr_2x"]); sr_list.append(r1)
        else:
            continue
        full_vec[idx] = r1
        r1_list.append(r1); r2_list.append(r2)
        yr_nets[int(k["year"])] += r1

    a1, a2 = np.asarray(r1_list, dtype=np.float64), np.asarray(r2_list, dtype=np.float64)
    gw1, gl1 = float(a1[a1 > 0].sum()) if len(a1) else 0.0, float(-a1[a1 < 0].sum()) if len(a1) else 0.0
    gw2, gl2 = float(a2[a2 > 0].sum()) if len(a2) else 0.0, float(-a2[a2 < 0].sum()) if len(a2) else 0.0
    pf1 = round(gw1 / gl1, 3) if gl1 > 1e-9 else None
    pf2 = round(gw2 / gl2, 3) if gl2 > 1e-9 else None

    cum = np.cumsum(full_vec)
    pk = np.maximum.accumulate(np.r_[0.0, cum])[1:]
    max_dd_r = float(np.max(pk - cum)) if len(cum) else 0.0
    sd = float(np.std(full_vec, ddof=1)) if len(full_vec) > 2 else 0.0
    sharpe = (float(np.mean(full_vec)) / sd * math.sqrt(50.0)) if sd > 1e-12 else 0.0
    dn_sd = float(np.sqrt(np.mean(np.minimum(0.0, full_vec) ** 2)))
    sortino = (float(np.mean(full_vec)) / dn_sd * math.sqrt(50.0)) if dn_sd > 1e-12 else 0.0

    return {
        "model": name, "trades": int(len(a1)),
        "win_rate_pct": round(float(np.mean(a1 > 0.0) * 100.0), 1) if len(a1) else 0.0,
        "buy_trades": len(br_list), "buy_1x_r": round(float(sum(br_list)), 2),
        "sell_trades": len(sr_list), "sell_1x_r": round(float(sum(sr_list)), 2),
        "net_r_1x": round(float(a1.sum()), 2), "net_r_2x": round(float(a2.sum()), 2),
        "pf": pf1, "pf_2x": pf2, "sharpe_ann": round(sharpe, 2), "sortino_ann": round(sortino, 2),
        "max_dd_r": round(max_dd_r, 2),
        "pos_years": sum(1 for v in yr_nets.values() if v > 0.0),
        "yr_nets": {str(y): round(v, 2) for y, v in yr_nets.items()},
        "tiers_guard_off": _sim_tiers(keys, action_map, False, api_50k_usd),
        "tiers_guard_on": _sim_tiers(keys, action_map, True, api_50k_usd),
        "tiers": _sim_tiers(keys, action_map, True, api_50k_usd),  # symmetric default for website
        "_vec": full_vec,
    }


def main() -> None:
    keys = json.loads(KEY_PATH.read_text(encoding="utf-8"))["keys"]
    rows: list[dict[str, Any]] = []

    # 1. Talyon strict OOS models (NO exclusive post-hoc spread gate!)
    for label, prefix, arr_key in [
        ("Talyon v9 Pooled Master RL (Strict OOS)", "oos_sigs_v9_", "master_rl"),
        ("Talyon v9 Distilled Nano (Strict OOS)", "oos_sigs_v9_", "nano_v9"),
        ("Talyon Nexus-Nano v8 (Strict OOS)", "oos_sigs_v8_", "nano_v8"),
    ]:
        ckpts = {sym: np.load(ROOT / "build" / "tradebench" / f"{prefix}{sym}.npz")[arr_key].astype(np.int32)
                 for sym in ("BTCUSD", "ETHUSD", "GBPJPY", "SPX500")
                 if (ROOT / "build" / "tradebench" / f"{prefix}{sym}.npz").exists() and arr_key in np.load(ROOT / "build" / "tradebench" / f"{prefix}{sym}.npz")}
        if ckpts:
            mp = {}
            for k in keys:
                arr = ckpts.get(k["symbol"]); bi = int(k.get("bar_idx", -1))
                if arr is not None and 0 <= bi < len(arr):
                    s = int(arr[bi]); mp[k["id"]] = "BUY" if s == 1 else ("SELL" if s == -1 else "WAIT")
                else:
                    mp[k["id"]] = "WAIT"
            rows.append(eval_series(label, keys, mp, api_50k_usd=0.005))

    # 2. ALL Google + any external yearly response packs in `responses/`
    known_meta = {
        "gemini_4_neon": ("Google Gemini 4 Neon (6-Yr Blind)", 97.50),
        "gemini_helium": ("Google Gemini Helium (6-Yr Blind)", 11.75),
        "gemini_4_carbon": ("Google Gemini 4 Carbon (6-Yr Blind)", 97.50),
        "gemini_4_hydrogen": ("Google Gemini 4 Hydrogen (6-Yr Blind)", 11.75),
        "gemini_orch_neon": ("Google Orchestrator Neon (6-Yr Blind)", 15.00),
        "gemini_orch_carbon": ("Google Orchestrator Carbon (6-Yr Blind)", 15.00),
    }
    slugs = sorted({p.stem.rsplit("_", 1)[0] for p in RESP_DIR.glob("*_202*.json")}) if RESP_DIR.exists() else []
    for slug in slugs:
        disp, api_50k = known_meta.get(slug, (slug, 25.0))
        merged = {}
        for yr in (2021, 2022, 2023, 2024, 2025, 2026):
            p = RESP_DIR / f"{slug}_{yr}.json"
            if p.exists():
                doc = json.loads(p.read_text(encoding="utf-8"))
                preds = doc.get("predictions", doc)
                if isinstance(preds, dict):
                    for k_id, v in preds.items():
                        merged[str(k_id)] = _norm_ans(v)
        if len(merged) == len(keys):
            rows.append(eval_series(disp, keys, merged, api_50k_usd=api_50k))

    # 3. Naive & Classical Baselines (symmetric: NO exclusive spread gate!)
    snaps = {}
    for yr in (2021, 2022, 2023, 2024, 2025, 2026):
        pp = OUT_DIR / f"wf_pack_{yr}.json"
        if pp.exists():
            for it in json.loads(pp.read_text(encoding="utf-8")).get("items", []):
                snaps[it["id"]] = it["snap"]
    rows.append(eval_series("Baseline: Always BUY (Buy & Hold)", keys, {k["id"]: "BUY" for k in keys}, 0.0))
    rows.append(eval_series("Baseline: Always SELL", keys, {k["id"]: "SELL" for k in keys}, 0.0))
    rows.append(eval_series("Baseline: Always WAIT", keys, {k["id"]: "WAIT" for k in keys}, 0.0))
    rows.append(eval_series("Baseline: Classical EMA-20 Trend", keys, {
        k["id"]: ("BUY" if snaps.get(k["id"], {}).get("z", {}).get("ema", 0) > 0.35 else ("SELL" if snaps.get(k["id"], {}).get("z", {}).get("ema", 0) < -0.35 else "WAIT"))
        for k in keys
    }, 0.0))
    rows.append(eval_series("Baseline: Classical RSI-14 MeanRev", keys, {
        k["id"]: ("BUY" if snaps.get(k["id"], {}).get("z", {}).get("rsi", 0) < -0.70 else ("SELL" if snaps.get(k["id"], {}).get("z", {}).get("rsi", 0) > 0.70 else "WAIT"))
        for k in keys
    }, 0.0))

    # Sort by 2x Stress Net R descending; compute Exact DSR (excluding Always_BUY/SELL/WAIT strawmen from cs_var) + Stationary Block Bootstrap!
    rows.sort(key=lambda r: r["net_r_2x"], reverse=True)
    vecs = {r["model"]: r.pop("_vec") for r in rows}
    straw = {"Baseline: Always BUY (Buy & Hold)", "Baseline: Always SELL", "Baseline: Always WAIT"}
    srs = [float(np.mean(v) / np.std(v, ddof=1)) for m, v in vecs.items() if m not in straw and np.std(v, ddof=1) > 1e-12]
    cs_var = float(np.var(srs, ddof=1)) if len(srs) > 2 else 1e-4
    n_cand = max(2, sum(1 for m in vecs if m not in straw))
    for r in rows:
        r["deflated_sharpe_prob"] = seq_eng.exact_deflated_sharpe(vecs[r["model"]], cs_var, n_cand)

    boot_out = []
    active_rows = [r for r in rows if r["trades"] >= 20]
    if active_rows:
        ref_m = active_rows[0]["model"]
        for comp in rows:
            if comp["model"] == ref_m:
                continue
            bt = seq_eng.stationary_block_bootstrap(vecs[ref_m], vecs[comp["model"]], avg_block_len=10)
            boot_out.append({"a": ref_m, "b": comp["model"], **bt})

    REPORT_PATH.write_text(json.dumps({"rows": rows, "stationary_block_bootstrap": boot_out}, indent=2), encoding="utf-8")
    print("\n=== TRACK 4 — 6-YEAR WALK-FORWARD (300 BARS, SYMMETRIC, EXACT DSR + STATIONARY BOOTSTRAP) ===")
    for r in rows:
        pf_s = f"{r['pf']:.2f}" if r["pf"] is not None else " inf"
        print(f"  {r['model']:<40} | {r['trades']:3d}t | 1x={r['net_r_1x']:+6.2f}R | 2x={r['net_r_2x']:+6.2f}R | PF={pf_s} | Sh={r['sharpe_ann']:+.2f} | DSR={r['deflated_sharpe_prob']:.2f} | DD={r['max_dd_r']:.1f}R | {r['pos_years']}/6y")


if __name__ == "__main__":
    main()
