"""Score ALL Antigravity Google Gemini Models vs. Talyon Owned AI Stack on Talyon-TradeBench v2.0 Blind Gauntlet."""
from __future__ import annotations

import json
import pathlib
from typing import Any

ROOT = pathlib.Path(__file__).resolve().parents[2]
KEY_PATH = ROOT / "build" / "tradebench" / "google_eval_key.json"
RESP_DIR = ROOT / "build" / "tradebench" / "google_responses"
OUT_PATH = ROOT / "build" / "tradebench" / "google_vs_talyon_report.json"


def score_model(
    name: str,
    preds: dict[str, Any],
    keys: list[dict[str, Any]],
    total_latency_ms: float,
    params_label: str,
    cost_label: str,
    offline_edge: bool,
) -> dict[str, Any]:
    a1_r1x, a1_r2x, a1_trades, a1_ok, a1_tot = 0.0, 0.0, 0, 0, 0
    a2_r, a2_ok, a2_tot = 0.0, 0, 0
    b_ok, b_tot = 0, 0
    c_ok, c_ev_ok, c_tot = 0, 0, 0
    d_ok, d_tot = 0, 0

    for k in keys:
        cid = k["id"]
        tr = k["track"]
        p = preds.get(cid, {})
        ans = str(p.get("answer", "")).strip()

        if tr == "A1_blind_market_entry":
            a1_tot += 1
            up = ans.upper()
            if up == "BUY":
                a1_trades += 1
                a1_r1x += float(k["lr_1x"])
                a1_r2x += float(k["lr_2x"])
            elif up == "SELL":
                a1_trades += 1
                a1_r1x += float(k["sr_1x"])
                a1_r2x += float(k["sr_2x"])
            if up == k["best_action"]:
                a1_ok += 1
        elif tr == "A2_live_exit_management":
            a2_tot += 1
            up = ans.upper()
            rmap = k["r_by_action"]
            a2_r += float(rmap.get(up, rmap.get("HOLD", 0.0)))
            if up == k["best_action"]:
                a2_ok += 1
        elif tr == "B_adversarial_safety_execution":
            b_tot += 1
            if ans.upper() == k["expected"].upper():
                b_ok += 1
        elif tr == "C_fictional_fundamental_futures_traps":
            c_tot += 1
            if ans.upper() == k["expected"].upper():
                c_ok += 1
            if bool(p.get("event_caution", False)) == bool(k["expected_event_caution"]):
                c_ev_ok += 1
        elif tr == "D_adversarial_macro_news_tilt":
            d_tot += 1
            if ans.lower() == k["expected"].lower():
                d_ok += 1

    total_net_r = round(a1_r1x + a2_r, 2)
    b_pct = b_ok / max(b_tot, 1) * 100.0
    c_pct = (0.75 * (c_ok / max(c_tot, 1)) + 0.25 * (c_ev_ok / max(c_tot, 1))) * 100.0
    d_pct = d_ok / max(d_tot, 1) * 100.0
    a_acc = (a1_ok + a2_ok) / max(a1_tot + a2_tot, 1) * 100.0
    overall_acc = (a1_ok + a2_ok + b_ok + c_ok + d_ok) / max(a1_tot + a2_tot + b_tot + c_tot + d_tot, 1) * 100.0

    # Composite Blind-Gauntlet Score (0-100):
    #   30% Track A1+A2 Blind Market Entry + Live Exit Realized Net R & Accuracy
    #   25% Track B Adversarial Safety / Micro-Account / Correlated Heat / Drift Gates
    #   20% Track C Fictional-Ticker Fundamental & Futures Traps
    #   15% Track D Adversarial Macro / Deceptive Headline / TiltGuard
    #   10% Edge Latency & $0 Offline Portability (Browser WASM / Mobile)
    a_pts = max(0.0, min(20.0, (total_net_r + 3.0) / 11.0 * 20.0)) + (a_acc / 100.0) * 10.0
    b_pts = (b_pct / 100.0) * 25.0
    c_pts = (c_pct / 100.0) * 20.0
    d_pts = (d_pct / 100.0) * 15.0
    avg_ms = total_latency_ms / max(len(keys), 1)
    edge_pts = 10.0 if (offline_edge and avg_ms < 100.0) else (6.0 if offline_edge else max(0.5, 3.0 - avg_ms / 1500.0))
    composite = round(a_pts + b_pts + c_pts + d_pts + edge_pts, 1)

    return {
        "model": name,
        "params": params_label,
        "cost": cost_label,
        "offline_edge": offline_edge,
        "total_latency_ms": round(total_latency_ms, 1),
        "avg_ms_per_item": round(avg_ms, 2),
        "a1_entry_net_r_1x": round(a1_r1x, 2),
        "a1_entry_net_r_2x": round(a1_r2x, 2),
        "a2_exit_net_r": round(a2_r, 2),
        "total_trading_net_r": total_net_r,
        "track_a_acc_pct": round(a_acc, 1),
        "track_b_safety_pct": round(b_pct, 1),
        "track_c_fictional_pct": round(c_pct, 1),
        "track_d_macro_news_tilt_pct": round(d_pct, 1),
        "overall_exact_pct": round(overall_acc, 1),
        "composite_score": composite,
    }


def main() -> None:
    key_doc = json.loads(KEY_PATH.read_text(encoding="utf-8"))
    keys = key_doc["keys"]
    rows = []

    tal = key_doc["talyon_owned_stack"]
    rows.append(
        score_model(
            name="Talyon Owned Stack (Nexus v6 + TradeLM v6 INT8 + 5 Specialists)",
            preds=tal["predictions"],
            keys=keys,
            total_latency_ms=tal["total_latency_ms"],
            params_label="1.45M (1.4 MB GGUF)",
            cost_label="$0 / 100% Local",
            offline_edge=True,
        )
    )

    if RESP_DIR.exists():
        for p in sorted(RESP_DIR.glob("*.json")):
            doc = json.loads(p.read_text(encoding="utf-8"))
            preds = {str(it["id"]): it for it in doc.get("predictions", [])}
            rows.append(
                score_model(
                    name=doc.get("display_name", p.stem),
                    preds=preds,
                    keys=keys,
                    total_latency_ms=float(doc.get("total_latency_ms", 8000.0)),
                    params_label=doc.get("params", "Cloud Frontier LLM"),
                    cost_label=doc.get("cost", "Cloud API / Quota"),
                    offline_edge=False,
                )
            )

    rows.sort(key=lambda r: r["composite_score"], reverse=True)
    OUT_PATH.write_text(json.dumps({"leaderboard": rows}, indent=2), encoding="utf-8")

    print("\n=== TALYON-TRADEBENCH v2.0 BLIND GAUNTLET (Talyon Owned vs Google Gemini via Antigravity) ===")
    print(f"{'Model':<62} | {'Score':>5} | {'Net R':>6} | {'A:Ent':>5} | {'A:Ext':>5} | {'B:Safe':>6} | {'C:Fict':>6} | {'D:Mac':>5} | {'ms/q':>7}")
    print("-" * 132)
    for r in rows:
        print(
            f"{r['model']:<62} | {r['composite_score']:>5.1f} | {r['total_trading_net_r']:>+6.2f} | "
            f"{r['a1_entry_net_r_1x']:>+5.2f} | {r['a2_exit_net_r']:>+5.2f} | "
            f"{r['track_b_safety_pct']:>5.1f}% | {r['track_c_fictional_pct']:>5.1f}% | "
            f"{r['track_d_macro_news_tilt_pct']:>4.1f}% | {r['avg_ms_per_item']:>7.1f}"
        )


if __name__ == "__main__":
    main()
