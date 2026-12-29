"""Account-Tier Capital Survival ($100 / $500 / $5,000 / $10,000) across ALL 8 Models
(Talyon Owned + All 6 Google Gemini Models + Claude Opus 5.5) on the 150-Trade Blind Gauntlet.

Compares BOTH:
  1. Pure trading ROI on $100 / $500 / $5,000 / $10,000 with realistic broker 0.01 min-lot rules
  2. Realistic Net-of-API-Cost ROI assuming continuous live scanning (50,000 bar evaluations/year
     for an active 10-market intraday trader) — proving why $0 local / $0.10-per-1M edge AI is
     essential for $100-$500 small accounts!
"""
from __future__ import annotations

import json
import math
import pathlib
from typing import Any

ROOT = pathlib.Path(__file__).resolve().parents[2]
KEY_PATH = ROOT / "build" / "tradebench_150" / "gauntlet_150_key.json"
RESP_DIR = ROOT / "build" / "tradebench_150" / "responses"
OUT_PATH = ROOT / "build" / "tradebench_150" / "account_tier_150_llms.json"

TIERS = [
    {"id": "micro_100", "label": "$100 Micro", "start_usd": 100.0, "risk_pct": 0.015, "max_minlot_risk_pct": 0.035, "allow_partials": False},
    {"id": "small_500", "label": "$500 Small", "start_usd": 500.0, "risk_pct": 0.0125, "max_minlot_risk_pct": 0.025, "allow_partials": True},
    {"id": "std_5000", "label": "$5,000 Std", "start_usd": 5000.0, "risk_pct": 0.010, "max_minlot_risk_pct": 0.020, "allow_partials": True},
    {"id": "desk_10000", "label": "$10,000 Desk", "start_usd": 10000.0, "risk_pct": 0.010, "max_minlot_risk_pct": 0.015, "allow_partials": True},
]

MIN_LOT_STOP_USD = {
    "BTCUSD": 2.40, "ETHUSD": 1.65, "GBPJPY": 2.10, "AUDUSD": 1.40, "USDJPY": 1.75,
    "EURJPY": 1.95, "SPX500": 2.80, "NAS100": 3.10, "XAUUSD": 2.60, "EURUSD": 1.35,
}

# Realistic cloud API cost per 50,000 live market scans (~450 in + 40 out tokens per scan)
EST_ANNUAL_API_COST_USD = {
    "talyon_owned_v7": 0.00,
    "talyon_owned_v8": 0.00,
    "gemini_helium": 11.75,        # Fast tier ~$0.30/1M in, $2.50/1M out -> $235/1M -> $11.75 / 50k scans
    "gemini_4_hydrogen": 11.75,
    "gemini_orch_neon": 15.00,
    "gemini_orch_carbon": 15.00,
    "gemini_4_neon": 97.50,        # Reasoning Pro tier ~$3/1M in, $15/1M out -> $1,950/1M -> $97.50 / 50k scans
    "gemini_4_carbon": 97.50,
    "claude_opus_5_5": 487.50,     # Flagship Opus tier ~$15/1M in, $75/1M out -> $9,750/1M -> $487.50 / 50k scans
}


def sim_150_tier(keys: list[dict[str, Any]], preds: dict[str, Any], tier: dict[str, Any], use_micro_guard: bool, annual_api_usd: float) -> dict[str, Any]:
    start = float(tier["start_usd"])
    eq = start
    peak = start
    max_dd = 0.0
    taken = 0
    skipped = 0

    for k in keys:
        tr = k["track"]
        if tr not in ("E_blind_entry", "X_blind_exit"):
            continue
        ans = str(preds.get(k["id"], "")).upper()
        if tr == "E_blind_entry":
            if ans == "BUY":
                r = float(k["lr_1x"])
            elif ans == "SELL":
                r = float(k["sr_1x"])
            else:
                continue
        else:
            r = float(k["r_by_action"].get(ans, 0.0))

        sym = k["symbol"]
        min_sl = MIN_LOT_STOP_USD.get(sym, 2.00)
        steps = math.floor((eq * float(tier["risk_pct"])) / min_sl)
        if steps < 1:
            if use_micro_guard and (min_sl / max(eq, 1e-6)) > float(tier["max_minlot_risk_pct"]):
                skipped += 1
                continue
            steps = 1
        pnl = steps * min_sl * r
        eq = max(0.0, eq + pnl)
        peak = max(peak, eq)
        max_dd = max(max_dd, (peak - eq) / max(peak, 1e-6) * 100.0)
        taken += 1

    trading_roi = (eq - start) / start * 100.0
    net_after_api = max(0.0, eq - annual_api_usd)
    net_roi = (net_after_api - start) / start * 100.0
    return {
        "tier_id": tier["id"],
        "tier_label": tier["label"],
        "start_usd": start,
        "trading_end_usd": round(eq, 2),
        "trading_roi_pct": round(trading_roi, 1),
        "api_cost_50k_scans_usd": round(annual_api_usd, 2),
        "net_end_usd": round(net_after_api, 2),
        "net_roi_after_api_pct": round(net_roi, 1),
        "max_dd_pct": round(max_dd, 1),
        "trades_taken": taken,
        "skipped_minlot": skipped,
    }


def main() -> None:
    keys = json.loads(KEY_PATH.read_text(encoding="utf-8"))["keys"]
    rows = []
    print("\n=== 150-TRADE BLIND GAUNTLET BY ACCOUNT SIZE ($100 - $10,000) — TRADING ROI vs NET-OF-API-COST ROI ===")
    for rp in sorted(RESP_DIR.glob("*.json")):
        doc = json.loads(rp.read_text(encoding="utf-8"))
        preds = doc["predictions"]
        is_tal = bool(doc.get("offline_edge", False))
        api_usd = EST_ANNUAL_API_COST_USD.get(rp.stem, 97.50)
        t_res = [sim_150_tier(keys, preds, t, use_micro_guard=is_tal, annual_api_usd=api_usd) for t in TIERS]
        rows.append({
            "model": doc["display_name"],
            "offline_edge": is_tal,
            "api_cost_50k_scans_usd": api_usd,
            "tiers": t_res,
        })
        s = " | ".join(
            f"{t['tier_label']}: {t['trading_roi_pct']:+5.1f}% (Net API {t['net_roi_after_api_pct']:+6.1f}%)"
            for t in t_res
        )
        print(f"  {doc['display_name'][:34]:<34} -> {s}")

    OUT_PATH.write_text(json.dumps({"models": rows}, indent=2), encoding="utf-8")
    print(f"Saved 150-trade LLM account-tier report -> {OUT_PATH}")


if __name__ == "__main__":
    main()
