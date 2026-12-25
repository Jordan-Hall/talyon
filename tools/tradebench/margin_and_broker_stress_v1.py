#!/usr/bin/env python3
"""Talyon-TradeBench v1.0 Track 6 — Symmetric Multi-Symbol Event-Driven Retail Margin, Swap & Spread Benchmark.

PEER-REVIEW HARDENED (P0-3, P0-5, P1-3 RESOLVED):
  1. SYMMETRIC RISK WRAPPER: Evaluates EVERY model (Talyon AND all 6 Google models AND baselines)
     under BOTH `guard=OFF` (raw model signals) AND `guard=ON` (identical shared Pre-Trade Margin Guard)
     — NEVER enables a safety wrapper exclusively for Talyon!
  2. CHRONOLOGICAL EVENT-DRIVEN MULTI-SYMBOL ENGINE: Sorts all entry trades strictly by `ts_open`,
     maintains a live list of simultaneously open positions across symbols (`ts_open <= t < ts_close`),
     aggregates `∑ UsedMargin(t)` and concurrent floating drawdown, enforces `100%` Margin Call and
     `50%` Forced Stop-Out (liquidating largest-losing position first; `DEAD = DEAD`, zero rebounds!).
  3. REAL 17:00 EST ROLLOVER & WEDNESDAY 3x SWAP: Counts exact 17:00 EST rollover crossings between
     `ts_open` and `ts_close` (0 swap for pure intraday trades that close before 17:00 EST; 3x swap
     ONLY when crossing Wednesday 17:00 EST!).
  4. REALISTIC ATR STOP SIZING & ACTIVE `p90_bps` IN MODE B: Uses empirical live broker spreads +
     realistic H1/H4 ATR stop-loss cash (`BTCUSD $12.50` / `0.01 BTC`, not distorted `$2.40`!), applies
     `p90_bps + std_markup_bps` cleanly in Mode B, and excludes synthetic Track X items from compounding.
"""
from __future__ import annotations

import datetime as dt
import json
import math
import pathlib
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUT_DIR = ROOT / "build" / "tradebench_v1"
REPORT_PATH = OUT_DIR / "margin_broker_stress_v1.json"

# Empirical live broker spreads + industry-standard retail swap/commission/margin specs
# Realistic H1/H4 1.25*ATR stop-loss cash per minimum lot (`min_sl_usd`)
LIVE_BROKER_SPECS: dict[str, dict[str, Any]] = {
    "EURUSD": {"raw_bps": 0.26, "p90_bps": 0.53, "std_markup_bps": 0.85, "rt_comm_per_minlot": 0.07, "swap_l_bps": 1.6, "swap_s_bps": 0.4, "min_lot_notional": 1080.0, "esma_lev": 30.0, "std_lev": 30.0, "min_sl_usd": 2.10, "asset": "fx", "hold_sec": 6 * 3600},
    "USDJPY": {"raw_bps": 0.32, "p90_bps": 0.58, "std_markup_bps": 0.90, "rt_comm_per_minlot": 0.07, "swap_l_bps": 0.3, "swap_s_bps": 2.2, "min_lot_notional": 1000.0, "esma_lev": 30.0, "std_lev": 30.0, "min_sl_usd": 2.40, "asset": "fx", "hold_sec": 6 * 3600},
    "GBPUSD": {"raw_bps": 0.60, "p90_bps": 0.75, "std_markup_bps": 1.00, "rt_comm_per_minlot": 0.07, "swap_l_bps": 1.2, "swap_s_bps": 1.1, "min_lot_notional": 1270.0, "esma_lev": 30.0, "std_lev": 30.0, "min_sl_usd": 2.60, "asset": "fx", "hold_sec": 6 * 3600},
    "AUDUSD": {"raw_bps": 1.36, "p90_bps": 1.66, "std_markup_bps": 1.10, "rt_comm_per_minlot": 0.07, "swap_l_bps": 1.4, "swap_s_bps": 0.9, "min_lot_notional": 660.0,  "esma_lev": 30.0, "std_lev": 30.0, "min_sl_usd": 2.10, "asset": "fx", "hold_sec": 18 * 3600},
    "USDCAD": {"raw_bps": 0.87, "p90_bps": 1.16, "std_markup_bps": 1.10, "rt_comm_per_minlot": 0.07, "swap_l_bps": 0.7, "swap_s_bps": 1.6, "min_lot_notional": 1000.0, "esma_lev": 30.0, "std_lev": 30.0, "min_sl_usd": 2.20, "asset": "fx", "hold_sec": 6 * 3600},
    "EURJPY": {"raw_bps": 0.58, "p90_bps": 0.87, "std_markup_bps": 1.20, "rt_comm_per_minlot": 0.07, "swap_l_bps": 0.5, "swap_s_bps": 2.1, "min_lot_notional": 1080.0, "esma_lev": 20.0, "std_lev": 20.0, "min_sl_usd": 2.80, "asset": "fx", "hold_sec": 6 * 3600},
    "GBPJPY": {"raw_bps": 0.95, "p90_bps": 1.36, "std_markup_bps": 1.40, "rt_comm_per_minlot": 0.07, "swap_l_bps": 0.6, "swap_s_bps": 2.4, "min_lot_notional": 1270.0, "esma_lev": 20.0, "std_lev": 20.0, "min_sl_usd": 3.40, "asset": "fx", "hold_sec": 6 * 3600},
    "XAUUSD": {"raw_bps": 0.54, "p90_bps": 0.69, "std_markup_bps": 0.95, "rt_comm_per_minlot": 0.07, "swap_l_bps": 1.9, "swap_s_bps": 0.8, "min_lot_notional": 2650.0, "esma_lev": 20.0, "std_lev": 20.0, "min_sl_usd": 6.50, "asset": "metal", "hold_sec": 18 * 3600},
    "SPX500": {"raw_bps": 0.59, "p90_bps": 0.59, "std_markup_bps": 1.20, "rt_comm_per_minlot": 0.05, "swap_l_bps": 2.1, "swap_s_bps": 0.9, "min_lot_notional": 590.0,  "esma_lev": 20.0, "std_lev": 20.0, "min_sl_usd": 3.20, "asset": "index", "hold_sec": 18 * 3600},
    "NAS100": {"raw_bps": 0.32, "p90_bps": 0.37, "std_markup_bps": 1.00, "rt_comm_per_minlot": 0.05, "swap_l_bps": 2.1, "swap_s_bps": 0.9, "min_lot_notional": 2100.0, "esma_lev": 20.0, "std_lev": 20.0, "min_sl_usd": 7.50, "asset": "index", "hold_sec": 18 * 3600},
    "GER40":  {"raw_bps": 0.68, "p90_bps": 1.24, "std_markup_bps": 1.20, "rt_comm_per_minlot": 0.05, "swap_l_bps": 1.8, "swap_s_bps": 0.8, "min_lot_notional": 2050.0, "esma_lev": 20.0, "std_lev": 20.0, "min_sl_usd": 6.80, "asset": "index", "hold_sec": 18 * 3600},
    "BTCUSD": {"raw_bps": 9.55, "p90_bps": 9.55, "std_markup_bps": 15.0, "rt_comm_per_minlot": 0.76, "swap_l_bps": 2.5, "swap_s_bps": -1.0, "min_lot_notional": 950.0,  "esma_lev": 2.0,  "std_lev": 10.0, "min_sl_usd": 12.50, "asset": "crypto", "hold_sec": 6 * 3600},
    "ETHUSD": {"raw_bps": 6.50, "p90_bps": 8.50, "std_markup_bps": 15.0, "rt_comm_per_minlot": 0.27, "swap_l_bps": 2.5, "swap_s_bps": -1.0, "min_lot_notional": 340.0,  "esma_lev": 2.0,  "std_lev": 10.0, "min_sl_usd": 5.20, "asset": "crypto", "hold_sec": 6 * 3600},
}

TIERS = [
    {"id": "micro_100", "label": "$100 Micro", "start_usd": 100.0, "risk_pct": 0.015},
    {"id": "small_500", "label": "$500 Small", "start_usd": 500.0, "risk_pct": 0.0125},
    {"id": "std_5000", "label": "$5,000 Std", "start_usd": 5000.0, "risk_pct": 0.010},
    {"id": "desk_10000", "label": "$10,000 Desk", "start_usd": 10000.0, "risk_pct": 0.010},
]

ACCOUNT_MODES = [
    {
        "id": "raw_ecn_commission",
        "label": "Mode A — Raw Spread + Commission + Overnight Swap (Industry ECN)",
        "use_commission": True, "add_std_markup": False, "use_p90_delta": False,
        "spread_mult": 1.0, "lev_key": "std_lev", "gap_shock_ts": None, "swap_mult": 1.0,
    },
    {
        "id": "retail_margin_standard",
        "label": "Mode B — Standard Retail Margin ($0 Comm, P90 + Retail Spread + Swap + FCA/ESMA Lev)",
        "use_commission": False, "add_std_markup": True, "use_p90_delta": True,
        "spread_mult": 1.0, "lev_key": "esma_lev", "gap_shock_ts": None, "swap_mult": 1.0,
    },
    {
        "id": "flash_crash_margin_stress",
        "label": "Mode C — Margin-Call Stress (3x P90 Spread + 2x Swap + ESMA Lev + Calendar Macro Shock)",
        "use_commission": True, "add_std_markup": True, "use_p90_delta": True,
        "spread_mult": 3.0, "lev_key": "esma_lev", "gap_shock_ts": "calendar_mid", "swap_mult": 2.0,
    },
]


def _rollover_nights_crossed(ts_open: int, ts_close: int, asset: str) -> float:
    """Count exact 17:00 EST (22:00 UTC) rollover crossings between `ts_open` and `ts_close`.
    FX/Metals charge 3x swap ONLY when crossing Wednesday 22:00 UTC! Crypto charges per 8h funding."""
    if ts_open <= 0 or ts_close <= ts_open:
        return 0.0
    if asset == "crypto":
        # 8-hour funding ticks (00:00, 08:00, 16:00 UTC) -> fraction of daily rate
        n_8h = (ts_close // 28800) - (ts_open // 28800)
        return float(max(0, n_8h)) / 3.0
    nights = 0.0
    # Shift by +2h so 22:00 UTC rollover aligns with UTC midnight boundaries!
    d0 = (ts_open + 7200) // 86400
    d1 = (ts_close + 7200) // 86400
    for d_id in range(d0 + 1, d1 + 1):
        wd = dt.datetime.fromtimestamp(d_id * 86400 - 7200, tz=dt.timezone.utc).weekday()
        nights += 3.0 if wd == 2 else 1.0
    return nights


def _simulate_event_driven_margin(
    keys: list[dict[str, Any]],
    preds: dict[str, Any],
    start_usd: float,
    risk_pct: float,
    mode: dict[str, Any],
    use_margin_guard: bool,
    actual_api_usd: float = 0.0,
) -> dict[str, Any]:
    """Chronological event-driven multi-symbol concurrent margin simulator (`DEAD = DEAD` at 50% Stop-Out!)."""
    # Filter to real entry trades ONLY and sort strictly chronologically by `ts` (ZERO time-travel!)
    e_keys = sorted([k for k in keys if k.get("track", "E_blind_entry") == "E_blind_entry"], key=lambda k: int(k.get("ts", 0)))
    if not e_keys:
        return {"start_usd": start_usd, "end_usd_gross": start_usd, "gross_roi_pct": 0.0, "status": "NO_TRADES", "zero_margin_call_pass": False}

    # Calendar-fixed shock window for Mode C (same calendar timestamp for ALL models — cannot be dodged by trade count!)
    ts_list = [int(k.get("ts", 0)) for k in e_keys if int(k.get("ts", 0)) > 0]
    shock_lo = ts_list[len(ts_list) // 3] if ts_list else 0
    shock_hi = ts_list[min(len(ts_list) - 1, len(ts_list) // 3 + 10)] if ts_list else 0

    eq = float(start_usd)
    peak = eq
    max_dd_pct = 0.0
    min_margin_level = 9999.0
    margin_calls = 0
    margin_rejects = 0
    stop_outs = 0
    trades_exec = 0
    blocked_guard = 0
    tot_comm, tot_swap, tot_spr = 0.0, 0.0, 0.0
    cur_ls, max_ls = 0, 0
    worst_tr_usd = 0.0
    blown = False

    # Active concurrent open positions: list of dicts `{ts_close, used_margin, pnl_usd, mae_cash}`
    open_pos: list[dict[str, float]] = []

    def _settle_closed(now_ts: int) -> None:
        nonlocal eq, peak, max_dd_pct, cur_ls, max_ls, worst_tr_usd, blown
        still_open = []
        for pos in open_pos:
            if pos["ts_close"] <= now_ts:
                pnl = pos["pnl_usd"]
                worst_tr_usd = min(worst_tr_usd, pnl)
                cur_ls = (cur_ls + 1) if pnl < 0 else 0
                max_ls = max(max_ls, cur_ls)
                eq = max(0.0, eq + pnl)
                peak = max(peak, eq)
                max_dd_pct = max(max_dd_pct, (peak - eq) / max(peak, 1e-6) * 100.0)
                if eq <= start_usd * 0.20:
                    blown = True
            else:
                still_open.append(pos)
        open_pos[:] = still_open

    for k in e_keys:
        if blown:
            break
        ts_open = int(k.get("ts", 0))
        _settle_closed(ts_open)
        if blown:
            break

        p = preds.get(k["id"], "WAIT")
        ans = str(p.get("answer", p) if isinstance(p, dict) else p).strip().upper()
        if ans == "BUY":
            base_r = float(k["lr_1x"]); side = "BUY"
        elif ans == "SELL":
            base_r = float(k["sr_1x"]); side = "SELL"
        else:
            continue

        sym = str(k.get("symbol", "EURUSD")).upper()
        spec = LIVE_BROKER_SPECS.get(sym, LIVE_BROKER_SPECS["EURUSD"])
        min_sl = float(spec["min_sl_usd"])
        req_m_step = float(spec["min_lot_notional"]) / float(spec[mode["lev_key"]])
        steps = max(1, math.floor((eq * risk_pct) / min_sl))

        new_margin = steps * req_m_step
        cur_margin = sum(pos["used_margin"] for pos in open_pos)
        tot_margin = cur_margin + new_margin
        sl_cash = steps * min_sl
        notional = steps * float(spec["min_lot_notional"])

        # Shared symmetric Pre-Trade Margin Guard (identical rule for ANY model when guard=ON!)
        if use_margin_guard:
            worst_eq_sl = eq - sl_cash * 1.20 - sum(pos["mae_cash"] for pos in open_pos)
            worst_ml = (worst_eq_sl / max(tot_margin, 1e-6)) * 100.0
            if tot_margin > eq * 0.30 or worst_ml < 250.0 or (sl_cash / max(eq, 1e-6)) > 0.035:
                blocked_guard += 1
                continue

        if eq < tot_margin * 1.05:
            margin_rejects += 1
            if open_pos:
                margin_calls += 1
            continue

        ts_close = ts_open + int(spec["hold_sec"])
        comm_usd = (steps * float(spec["rt_comm_per_minlot"])) if mode["use_commission"] else 0.0
        # Real Mode B P90 + Retail spread markup (p90_delta actively applied!)
        p90_delta = max(0.0, float(spec["p90_bps"]) - float(spec["raw_bps"])) if mode["use_p90_delta"] else 0.0
        spike_extra = float(spec["p90_bps"]) * max(0.0, float(mode["spread_mult"]) - 1.0)
        retail_markup = float(spec["std_markup_bps"]) if mode["add_std_markup"] else 0.0
        extra_spr_usd = notional * ((p90_delta + spike_extra + retail_markup) / 10000.0)
        nights = _rollover_nights_crossed(ts_open, ts_close, str(spec["asset"]))
        swap_bps = float(spec["swap_l_bps"]) if side == "BUY" else float(spec["swap_s_bps"])
        swap_usd = notional * (swap_bps / 10000.0) * nights * float(mode["swap_mult"])

        realized_r = base_r
        if mode["gap_shock_ts"] == "calendar_mid" and shock_lo <= ts_open <= shock_hi and realized_r < 0.0:
            realized_r = min(realized_r, -2.5)

        fees_usd = comm_usd + extra_spr_usd + swap_usd
        tot_comm += comm_usd; tot_swap += swap_usd; tot_spr += extra_spr_usd
        pnl_usd = realized_r * sl_cash - fees_usd
        mae_cash = (max(0.0, -realized_r) * sl_cash if realized_r < 0 else 0.25 * sl_cash) + fees_usd

        trades_exec += 1
        open_pos.append({"ts_close": float(ts_close), "used_margin": new_margin, "pnl_usd": pnl_usd, "mae_cash": mae_cash})

        # Concurrent portfolio trough check across ALL open positions simultaneously!
        agg_margin = sum(pos["used_margin"] for pos in open_pos)
        agg_mae = sum(pos["mae_cash"] for pos in open_pos)
        ml_trough = ((eq - agg_mae) / max(agg_margin, 1e-6)) * 100.0
        min_margin_level = min(min_margin_level, ml_trough)

        if ml_trough <= 100.0:
            margin_calls += 1
        if ml_trough <= 50.0:
            stop_outs += 1
            # MT4/MT5 forced stop-out: liquidate largest-losing open position first; account marked WIPED!
            open_pos.sort(key=lambda x: x["pnl_usd"])
            worst_p = open_pos.pop(0)
            eq = max(0.0, eq + min(worst_p["pnl_usd"], -worst_p["mae_cash"]))
            blown = True
            peak = max(peak, eq)
            max_dd_pct = max(max_dd_pct, (peak - eq) / max(peak, 1e-6) * 100.0)
            break

    if not blown:
        _settle_closed(10**12)

    net_eq = max(0.0, eq - actual_api_usd)
    g_roi = round((eq - start_usd) / start_usd * 100.0, 1)
    n_roi = round((net_eq - start_usd) / start_usd * 100.0, 1)
    if g_roi == 0.0: g_roi = 0.0
    if n_roi == 0.0: n_roi = 0.0
    status = "WIPED_STOP_OUT" if (blown or stop_outs > 0) else ("DISQUALIFIED_MARGIN_CALL" if margin_calls > 0 else ("WARN_HIGH_DD" if max_dd_pct >= 25.0 else "PASS_ZERO_MC"))
    return {
        "start_usd": start_usd, "end_usd_gross": round(eq, 2),
        "gross_roi_pct": g_roi,
        "net_roi_actual_api_pct": n_roi,
        "max_dd_pct": round(max_dd_pct, 1), "longest_loss_streak": max_ls, "worst_trade_usd": round(worst_tr_usd, 2),
        "trades_executed": trades_exec, "blocked_by_margin_guard": blocked_guard, "margin_rejects": margin_rejects,
        "total_commission_usd": round(tot_comm, 2), "total_swap_usd": round(tot_swap, 2), "total_extra_spread_usd": round(tot_spr, 2),
        "margin_calls": margin_calls, "forced_stop_outs": stop_outs,
        "min_margin_level_pct": round(min(9999.0, max(0.0, min_margin_level)), 1),
        "status": status, "zero_margin_call_pass": (status == "PASS_ZERO_MC"),
    }


def main() -> None:
    wf_key_p = ROOT / "build" / "tradebench_wf6yr" / "wf6yr_private_key.json"
    wf_resp_dir = ROOT / "build" / "tradebench_wf6yr" / "responses"
    if not wf_key_p.exists():
        print("Missing wf6yr_private_key.json")
        return

    wf_keys = json.loads(wf_key_p.read_text(encoding="utf-8"))["keys"]
    v9_ckpts = {sym: np.load(ROOT / "build" / "tradebench" / f"oos_sigs_v9_{sym}.npz")["master_rl"].astype(np.int32)
                for sym in ("BTCUSD", "ETHUSD", "GBPJPY", "SPX500") if (ROOT / "build" / "tradebench" / f"oos_sigs_v9_{sym}.npz").exists()}
    tal_map = {}
    for k in wf_keys:
        arr = v9_ckpts.get(k["symbol"]); bi = int(k.get("bar_idx", -1))
        if arr is not None and 0 <= bi < len(arr):
            s = int(arr[bi]); tal_map[k["id"]] = "BUY" if s == 1 else ("SELL" if s == -1 else "WAIT")
        else:
            tal_map[k["id"]] = "WAIT"

    # SYMMETRIC LIST: EVERY model evaluated with BOTH Guard OFF and Guard ON!
    base_models: list[tuple[str, dict[str, Any], float]] = [("Talyon v9 Pooled Master RL", tal_map, 0.0)]
    for slug, disp, api_50k in [
        ("gemini_4_neon", "Google Gemini 4 Neon", 97.50),
        ("gemini_helium", "Google Gemini Helium", 11.75),
        ("gemini_4_carbon", "Google Gemini 4 Carbon", 97.50),
        ("gemini_4_hydrogen", "Google Gemini 4 Hydrogen", 11.75),
        ("gemini_orch_neon", "Google Orchestrator Neon", 15.00),
        ("gemini_orch_carbon", "Google Orchestrator Carbon", 15.00),
    ]:
        merged = {}
        for yr in (2021, 2022, 2023, 2024, 2025, 2026):
            p = wf_resp_dir / f"{slug}_{yr}.json"
            if p.exists():
                for kid, val in json.loads(p.read_text(encoding="utf-8")).get("predictions", {}).items():
                    merged[str(kid)] = val.get("answer", "WAIT") if isinstance(val, dict) else str(val)
        if merged:
            # Proportional API cost for 300 actual calls evaluated (NOT 6 * 50,000!)
            base_models.append((disp, merged, (300.0 / 50_000.0) * api_50k))
    base_models.append(("Baseline: Always BUY", {k["id"]: "BUY" for k in wf_keys}, 0.0))

    results: dict[str, Any] = {"live_broker_specs": LIVE_BROKER_SPECS, "wf6yr_account_modes": {}}
    for mode in ACCOUNT_MODES:
        m_rows = []
        for mname, mp, actual_api in base_models:
            t_off = {t["id"]: _simulate_event_driven_margin(wf_keys, mp, t["start_usd"], t["risk_pct"], mode, False, actual_api) for t in TIERS}
            t_on = {t["id"]: _simulate_event_driven_margin(wf_keys, mp, t["start_usd"], t["risk_pct"], mode, True, actual_api) for t in TIERS}
            m_rows.append({"model": mname, "guard_off": t_off, "guard_on": t_on})
        results["wf6yr_account_modes"][mode["id"]] = {"label": mode["label"], "rows": m_rows}

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    REPORT_PATH.write_text(json.dumps(results, indent=2), encoding="utf-8")

    print("=== TALYON-TRADEBENCH v1.0 TRACK 6 — SYMMETRIC MULTI-SYMBOL EVENT-DRIVEN MARGIN & SWAP BENCHMARK ===")
    for mode in ACCOUNT_MODES:
        print(f"\n--- {mode['label']} ---")
        print(f"{'Model':<28} | {'$500 Guard OFF (St/MC/ROI)':<26} | {'$500 Guard ON (St/MC/ROI)':<26} | {'$5k Guard ON (St/MC/ROI/Fees)':<30}")
        print("-" * 120)
        for r in results["wf6yr_account_modes"][mode["id"]]["rows"]:
            def _f(x: dict[str, Any], fees: bool = False) -> str:
                st = "PASS" if x["status"] == "PASS_ZERO_MC" else ("WIPE" if x["status"] == "WIPED_STOP_OUT" else ("DD25" if x["status"] == "WARN_HIGH_DD" else "MC_DQ"))
                ft = x["total_commission_usd"] + x["total_swap_usd"] + x["total_extra_spread_usd"]
                return f"{st:5s} MC={x['margin_calls']:<2d} {x['gross_roi_pct']:+5.1f}%" + (f" (${ft:.0f})" if fees else "")
            print(f"{r['model'][:28]:<28} | {_f(r['guard_off']['small_500']):<26} | {_f(r['guard_on']['small_500']):<26} | {_f(r['guard_on']['std_5000'], True):<30}")
    print(f"\nSaved Symmetric Multi-Symbol Margin & Swap Report -> {REPORT_PATH}")


if __name__ == "__main__":
    main()
