"""Score 6-Year Bar-by-Bar Walk-Forward (2021-2026, 300 strictly unseen bars) for
Google Gemini 4 Neon & Google Gemini Helium vs Talyon Nexus-Nano / Nexus-MoE (strict OOS),
including 1x & 2x spreads AND $100 / $500 / $5,000 / $10,000 Account-Tier Survival!"""
from __future__ import annotations

import json
import math
import pathlib
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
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
MIN_LOT_STOP_USD = {"BTCUSD": 2.40, "ETHUSD": 1.65, "GBPJPY": 2.10, "SPX500": 2.80}


def eval_series(name: str, keys: list[dict[str, Any]], action_map: dict[str, str], use_micro_guard: bool, annual_api_usd: float) -> dict[str, Any]:
    r1_list, r2_list, br_list, sr_list = [], [], [], []
    yr_nets: dict[int, float] = {y: 0.0 for y in (2021, 2022, 2023, 2024, 2025, 2026)}
    for k in keys:
        a = str(action_map.get(k["id"], "WAIT")).upper()
        if a == "BUY":
            r1, r2 = float(k["lr_1x"]), float(k["lr_2x"])
            br_list.append(r1)
        elif a == "SELL":
            r1, r2 = float(k["sr_1x"]), float(k["sr_2x"])
            sr_list.append(r1)
        else:
            continue
        r1_list.append(r1)
        r2_list.append(r2)
        yr_nets[int(k["year"])] += r1

    a1 = np.asarray(r1_list, dtype=np.float64)
    a2 = np.asarray(r2_list, dtype=np.float64)
    gw = float(a1[a1 > 0].sum()) if len(a1) else 0.0
    gl = float(-a1[a1 < 0].sum()) if len(a1) else 0.0
    pf = gw / gl if gl > 1e-9 else (9.99 if gw > 0 else 0.0)
    pos_y = sum(1 for v in yr_nets.values() if v > 0.0)
    # Full 300-bar R vector for Sharpe, Max DD (R), and paired bootstrap p-value!
    full_vec = np.array([
        float(k["lr_1x"]) if str(action_map.get(k["id"], "WAIT")).upper() == "BUY"
        else (float(k["sr_1x"]) if str(action_map.get(k["id"], "WAIT")).upper() == "SELL" else 0.0)
        for k in keys
    ], dtype=np.float64)
    cum = np.cumsum(full_vec)
    pk = np.maximum.accumulate(np.r_[0.0, cum])[1:]
    max_dd_r = float(np.max(pk - cum)) if len(cum) else 0.0
    sd_f = float(np.std(full_vec, ddof=1)) if len(full_vec) > 2 else 0.0
    sharpe_ann = (float(np.mean(full_vec)) / sd_f * math.sqrt(50.0)) if sd_f > 1e-12 else 0.0

    # Account-Tier 6-year survival simulation (gross & net of 6-yr API cost = 6 * annual_api_usd)
    tiers_out = []
    for t in TIERS:
        start = float(t["start_usd"])
        eq, peak, max_dd, blown = start, start, 0.0, False
        for k in keys:
            a = str(action_map.get(k["id"], "WAIT")).upper()
            if a == "BUY":
                r = float(k["lr_1x"])
            elif a == "SELL":
                r = float(k["sr_1x"])
            else:
                continue
            min_sl = MIN_LOT_STOP_USD.get(k["symbol"], 2.0)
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
        net_eq = max(0.0, eq - annual_api_usd * 6.0)
        net_roi = (net_eq - start) / start * 100.0
        tiers_out.append({
            "tier_id": t["id"],
            "tier_label": t["label"],
            "gross_roi_pct": round(gross_roi, 1),
            "net_roi_after_6yr_api_pct": round(net_roi, 1),
            "max_dd_pct": round(max_dd, 1),
            "survived_gross": not blown and max_dd < 50.0,
        })

    return {
        "model": name,
        "trades": int(len(a1)),
        "buy_trades": int(len(br_list)),
        "buy_1x_r": round(float(sum(br_list)), 2),
        "sell_trades": int(len(sr_list)),
        "sell_1x_r": round(float(sum(sr_list)), 2),
        "net_r_1x": round(float(a1.sum()), 2),
        "net_r_2x": round(float(a2.sum()), 2),
        "pf": round(float(pf), 3),
        "sharpe_ann": round(float(sharpe_ann), 2),
        "max_dd_r": round(float(max_dd_r), 2),
        "pos_years": int(pos_y),
        "yr_nets": {str(y): round(v, 2) for y, v in yr_nets.items()},
        "tiers": tiers_out,
        "_vec": full_vec,
    }


def main() -> None:
    keys = json.loads(KEY_PATH.read_text(encoding="utf-8"))["keys"]
    # 1. Talyon Strict OOS Nano v7 (and v8 automatically if oos_sigs_v8_{sym}.npz exists!)
    tal_map = {k["id"]: ("BUY" if k["talyon_nano_oos"] == 1 else ("SELL" if k["talyon_nano_oos"] == -1 else "WAIT")) for k in keys}
    rows = [eval_series("Talyon Nexus-Nano v7 (Strict OOS)", keys, tal_map, use_micro_guard=True, annual_api_usd=0.0)]

    v8_ckpts = {}
    for sym in ("BTCUSD", "ETHUSD", "GBPJPY", "SPX500"):
        p8 = ROOT / "build" / "tradebench" / f"oos_sigs_v8_{sym}.npz"
        if p8.exists():
            z = np.load(p8)
            if "nano_v8" in z:
                v8_ckpts[sym] = z["nano_v8"].astype(np.int32)
    if v8_ckpts:
        v8_map = {}
        for k in keys:
            arr = v8_ckpts.get(k["symbol"])
            bi = int(k.get("bar_idx", -1))
            if arr is not None and 0 <= bi < len(arr):
                s = int(arr[bi])
                v8_map[k["id"]] = "BUY" if s == 1 else ("SELL" if s == -1 else "WAIT")
            else:
                v8_map[k["id"]] = "WAIT"
        rows.insert(0, eval_series("Talyon Nexus-Nano v8 (Strict OOS)", keys, v8_map, use_micro_guard=True, annual_api_usd=0.0))

    # Auto-score strictly OOS v9 (Pooled Master RL & Distilled Nano) and v9.1 (14-Market Group-DRO) if present!
    for label, prefix, arr_key in [
        ("Talyon v9.1 Group-DRO Master (Strict OOS)", "oos_sigs_v9dro_", "master_dro"),
        ("Talyon v9 Pooled Master RL (Strict OOS)", "oos_sigs_v9_", "master_rl"),
        ("Talyon v9 Distilled Nano (Strict OOS)", "oos_sigs_v9_", "nano_v9"),
    ]:
        ckpts = {}
        for sym in ("BTCUSD", "ETHUSD", "GBPJPY", "SPX500"):
            p = ROOT / "build" / "tradebench" / f"{prefix}{sym}.npz"
            if p.exists():
                z = np.load(p)
                if arr_key in z:
                    ckpts[sym] = z[arr_key].astype(np.int32)
        if ckpts:
            mp = {}
            for k in keys:
                arr = ckpts.get(k["symbol"])
                bi = int(k.get("bar_idx", -1))
                spr = float(k.get("spr", 0.0))
                if arr is not None and 0 <= bi < len(arr) and spr <= 0.045:
                    s = int(arr[bi])
                    mp[k["id"]] = "BUY" if s == 1 else ("SELL" if s == -1 else "WAIT")
                else:
                    mp[k["id"]] = "WAIT"
            rows.insert(0, eval_series(label, keys, mp, use_micro_guard=True, annual_api_usd=0.0))

    # 2. Merge yearly Google responses for Neon & Helium
    for slug, disp, ann_api in [
        ("gemini_4_neon", "Google Gemini 4 Neon (6-Yr Blind)", 97.50),
        ("gemini_helium", "Google Gemini Helium (6-Yr Blind)", 11.75),
    ]:
        merged: dict[str, str] = {}
        for yr in (2021, 2022, 2023, 2024, 2025, 2026):
            p = RESP_DIR / f"{slug}_{yr}.json"
            if p.exists():
                doc = json.loads(p.read_text(encoding="utf-8"))
                preds = doc.get("predictions", doc)
                if isinstance(preds, dict):
                    merged.update({str(k): str(v) for k, v in preds.items()})
        if merged:
            rows.append(eval_series(disp, keys, merged, use_micro_guard=False, annual_api_usd=ann_api))

    # 3. Naive & Classical Baselines on the EXACT same 300 unseen bars!
    snaps_by_id: dict[str, dict[str, Any]] = {}
    for yr in (2021, 2022, 2023, 2024, 2025, 2026):
        pp = OUT_DIR / f"wf_pack_{yr}.json"
        if pp.exists():
            for it in json.loads(pp.read_text(encoding="utf-8")).get("items", []):
                snaps_by_id[it["id"]] = it["snap"]

    rows.append(eval_series("Baseline: Always BUY (Buy & Hold)", keys, {k["id"]: "BUY" for k in keys}, False, 0.0))
    rows.append(eval_series("Baseline: Always SELL", keys, {k["id"]: "SELL" for k in keys}, False, 0.0))
    ema_m = {
        k["id"]: ("BUY" if snaps_by_id.get(k["id"], {}).get("z", {}).get("ema", 0) > 0.35 and float(k["spr"]) < 0.045
                  else ("SELL" if snaps_by_id.get(k["id"], {}).get("z", {}).get("ema", 0) < -0.35 and float(k["spr"]) < 0.045 else "WAIT"))
        for k in keys
    }
    rsi_m = {
        k["id"]: ("BUY" if snaps_by_id.get(k["id"], {}).get("z", {}).get("rsi", 0) < -0.70 and float(k["spr"]) < 0.045
                  else ("SELL" if snaps_by_id.get(k["id"], {}).get("z", {}).get("rsi", 0) > 0.70 and float(k["spr"]) < 0.045 else "WAIT"))
        for k in keys
    }
    rows.append(eval_series("Baseline: Classical EMA-20 Trend", keys, ema_m, False, 0.0))
    rows.append(eval_series("Baseline: Classical RSI-14 MeanRev", keys, rsi_m, False, 0.0))

    # Paired bootstrap p-values for top Talyon model vs Gemini Neon & baselines
    vecs = {r["model"]: r.pop("_vec") for r in rows}
    boot_out = []
    if rows:
        t_top = rows[0]["model"]
        rng = np.random.default_rng(42)
        for comp in rows[1:]:
            diff = vecs[t_top] - vecs[comp["model"]]
            idx = rng.integers(0, len(diff), size=(2000, len(diff)))
            s = diff[idx].sum(axis=1)
            boot_out.append({
                "a": t_top, "b": comp["model"],
                "diff_r": round(float(diff.sum()), 2),
                "ci_lo": round(float(np.percentile(s, 2.5)), 2),
                "ci_hi": round(float(np.percentile(s, 97.5)), 2),
                "p_value": round(float(np.mean(s <= 0.0)), 4),
            })

    REPORT_PATH.write_text(json.dumps({"rows": rows, "paired_bootstrap": boot_out}, indent=2), encoding="utf-8")
    print("\n=== 6-YEAR BAR-BY-BAR WALK-FORWARD (2021-2026, 300 BLIND BARS) — TALYON vs GEMINI vs BASELINES ===")
    for r in rows:
        tstr = " | ".join(f"{t['tier_label']}:{t['gross_roi_pct']:+.1f}% (Net {t['net_roi_after_6yr_api_pct']:+.1f}%)" for t in r["tiers"])
        print(f"  {r['model']:<42} | {r['trades']:3d}t | 1x={r['net_r_1x']:+6.2f}R | 2x={r['net_r_2x']:+6.2f}R | PF={r['pf']:.2f} | Sh={r['sharpe_ann']:+.2f} | DD={r['max_dd_r']:.1f}R | {r['pos_years']}/6y | {tstr}")
    if boot_out:
        print("\nPaired Bootstrap (300 Bars):")
        for b in boot_out:
            if "Gemini" in b["b"] or "Baseline:" in b["b"]:
                print(f"  {b['a'][:32]} vs {b['b'][:34]}: diff={b['diff_r']:+.2f}R, 95% CI=[{b['ci_lo']:+.2f}, {b['ci_hi']:+.2f}], p={b['p_value']:.4f}")


if __name__ == "__main__":
    main()
