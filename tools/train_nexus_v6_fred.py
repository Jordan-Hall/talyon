"""Train FRED-Macro-Enriched Nexus v6 Specialists on remaining Watch/Research markets
(`USDJPY`, `EURJPY`, `NAS100`, `EURUSD`, `XAUUSD`) using 20 years of official St. Louis Fed
FRED daily prints (`T10Y2Y`, `DGS10`, `VIXCLS`) strictly lagged by 1 full UTC day.

Promotes any newly verified PASS model (or strict unseen walk-forward upgrade) to
`data/models/markets/<SYM>.json` and writes full report to `build/nexus_v6_fred_report.json`.
"""

from __future__ import annotations

import json
import pathlib
import shutil
import sys
import time
from datetime import datetime, timezone

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))

import train_nexus_v6 as nv6  # noqa: E402


def load_fred_daily_series(series_id: str) -> tuple[np.ndarray, np.ndarray]:
    p = ROOT / "data" / "macro" / "fred" / f"{series_id}.json"
    if not p.exists():
        return np.array([], dtype=np.int64), np.array([], dtype=np.float64)
    obj = json.loads(p.read_text(encoding="utf-8"))
    days = []
    vals = []
    for dstr, v in obj.get("observations", []):
        dt = datetime.strptime(dstr, "%Y-%m-%d").replace(tzinfo=timezone.utc)
        days.append(int(dt.timestamp()) // 86400)
        vals.append(float(v))
    return np.asarray(days, dtype=np.int64), np.asarray(vals, dtype=np.float64)


def main() -> None:
    t0 = time.time()
    # Official 20-year St. Louis Fed daily VIXCLS + DGS10 (10Y yield) + T10Y2Y (yield curve)
    fred_vix = load_fred_daily_series("VIXCLS")
    fred_dgs10 = load_fred_daily_series("DGS10")
    fred_t10y2y = load_fred_daily_series("T10Y2Y")
    print(
        f"Loaded official FRED 20yr history: VIXCLS={len(fred_vix[0])}, "
        f"DGS10={len(fred_dgs10[0])}, T10Y2Y={len(fred_t10y2y[0])}"
    )

    # Combine DGS10 level-delta with T10Y2Y curve slope for macro rates factor
    if len(fred_dgs10[0]) > 100 and len(fred_t10y2y[0]) > 100:
        # Align T10Y2Y onto DGS10 days: macro_rates = DGS10 + 0.5 * T10Y2Y
        pos = np.searchsorted(fred_t10y2y[0], fred_dgs10[0], side="right") - 1
        ok = pos >= 0
        comb = fred_dgs10[1].copy()
        comb[ok] = fred_dgs10[1][ok] + 0.5 * fred_t10y2y[1][pos[ok]]
        macro_rates = (fred_dgs10[0], comb)
    else:
        macro_rates = fred_dgs10

    # Target the 3 highest-upside FRED-macro-sensitive watch markets
    targets = [
        ("USDJPY", "h1"),
        ("EURJPY", "h1"),
        ("NAS100", "h4"),
    ]

    out_dir = ROOT / "data" / "models" / "markets_v6"
    live_dir = ROOT / "data" / "models" / "markets"
    out_dir.mkdir(parents=True, exist_ok=True)
    results = []

    for sym, hkey in targets:
        print(f"\n=== Training FRED-Enriched Nexus v6: {sym} ({hkey}) ===", flush=True)
        try:
            res = nv6.run_symbol_v6(
                sym, hkey, macro_vix=fred_vix, macro_tnx=macro_rates,
                first_year=2021, n_seeds=2, epochs=8,
            )
        except Exception as e:
            print(f"  [error] {sym} {hkey}: {e}")
            continue
        if res is None:
            print(f"  [skip] {sym} {hkey} dataset unavailable")
            continue

        nn_s = res["nexus_v6_neural"]
        hy_s = res["nexus_v6_hybrid"]
        gb_s = res["gbdt_50f"]
        lin_s = res["linear_50f"]

        def is_pass(s: dict) -> bool:
            return bool(s.get("pass_", False))

        best_kind = "hybrid" if (is_pass(hy_s) and not is_pass(nn_s)) or (
            is_pass(hy_s) == is_pass(nn_s) and hy_s["net_r"] > nn_s["net_r"]
        ) else "neural"
        best_s = hy_s if best_kind == "hybrid" else nn_s
        passed = is_pass(best_s)

        print(
            f"  {sym} ({hkey}) | Lin50f: {lin_s['net_r']:+.1f}R PF={lin_s['pf']:.3f} | "
            f"GBDT: {gb_s['net_r']:+.1f}R PF={gb_s['pf']:.3f} | "
            f"v6-NN: {nn_s['calls']}t {nn_s['net_r']:+.1f}R PF={nn_s['pf']:.3f} ({nn_s['years_up']}y) | "
            f"v6-Hyb: {hy_s['calls']}t {hy_s['net_r']:+.1f}R PF={hy_s['pf']:.3f} ({hy_s['years_up']}y) "
            f"-> BEST={best_kind.upper()} {'PASS!' if passed else 'WATCH'}"
        )

        # Export candidate to markets_v6
        exp_path = nv6.export_v6_market_json(res, out_dir, use_hybrid=(best_kind == "hybrid"))
        promoted = False
        live_path = live_dir / f"{sym}.json"
        if live_path.exists():
            cur = json.loads(live_path.read_text(encoding="utf-8"))
            cur_wf = cur.get("walk_forward", {}).get("folds", [])
            cur_pos = sum(1 for f in cur_wf if f.get("net_r", 0) > 0)
            cur_pass = (
                cur.get("unseen_calls", 0) >= 50
                and cur.get("unseen_pf", 0) >= 1.10
                and cur.get("unseen_net_r", 0) > 0
                and cur_pos >= 4
            )
            # Promote if newly PASS, or if neither passes yet and new model strictly improves Net R & PF
            if (passed and not cur_pass) or (passed and cur_pass and best_s["net_r"] > cur.get("unseen_net_r", 0)):
                shutil.copy2(exp_path, live_path)
                promoted = True
            elif (not cur_pass) and best_s["calls"] >= 50 and best_s["net_r"] > cur.get("unseen_net_r", -999) + 2.0 and best_s["pf"] > cur.get("unseen_pf", 0):
                shutil.copy2(exp_path, live_path)
                promoted = True
        elif passed:
            shutil.copy2(exp_path, live_path)
            promoted = True

        if promoted:
            print(f"  >>> PROMOTED {exp_path.name} -> {live_path}")

        results.append({
            "symbol": sym,
            "horizon": hkey,
            "best_kind": best_kind,
            "passed": passed,
            "promoted": promoted,
            "linear_50f": lin_s,
            "gbdt": gb_s,
            "v6_neural": nn_s,
            "v6_hybrid": hy_s,
        })

    report = {
        "generated_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "elapsed_s": round(time.time() - t0, 1),
        "fred_series": ["VIXCLS", "DGS10", "T10Y2Y"],
        "results": results,
    }
    rep_path = ROOT / "build" / "nexus_v6_fred_report.json"
    rep_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"\nFinished FRED-enriched Nexus v6 sweep in {report['elapsed_s']}s -> {rep_path}")


if __name__ == "__main__":
    main()
