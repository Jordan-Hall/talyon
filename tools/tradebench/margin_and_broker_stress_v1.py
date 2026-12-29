#!/usr/bin/env python3
"""Talyon-TradeBench v1.1 Track 6 — Symmetric Multi-Symbol Event-Driven Retail Margin, Swap & Spread Benchmark.

CROSS-LAB AUDIT HARDENED (P0-2, P0-3, P0-4, P0-5, P1-4, P1-5 RESOLVED):
  1. ZERO LOOK-AHEAD IN PRE-TRADE MARGIN GUARD (P0-3): Replaces future `pos["mae_cash"]` peek with
     strictly causal scheduled stop risk `sum(pos["sl_cash"] * 1.20)` across currently open trades,
     and enforces tier-specific `max_minlot_risk_pct` from canonical `broker_specs.TIERS`.
  2. TRUE STOP-OUT LIQUIDATION & NO FALSE ORDER-REJECT MARGIN CALLS (P0-3 / Hydrogen P0-4):
     - Pre-trade insufficient-margin order rejects increment `margin_rejects` ONLY (never false `margin_calls`).
     - At `<= 50%` stop-out, liquidates worst open positions sequentially until `ML > 50%` or empty,
       and cleanly settles all remaining open positions (zero abandoned positions!).
  3. MINIMUM ACTIVITY GATE (P0-3): Accounts executing `< 25%` of model signals or `< 10` trades (when
     `signals >= 10`) are flagged `INSUFFICIENT_CAPITAL_LOCKED` (`zero_margin_call_pass = False`) rather
     than silently awarded `PASS_ZERO_MC` for trading 1–4 times in 6 years!
  4. REAL HORIZON `hold_sec` (16h H1 / 48h H4), FULL CRYPTO SPREAD & POSITIVE RETAIL CFD SWAPS (P0-4):
     Imports canonical `broker_specs.BROKER_SPECS` (deducting missing `max(0, raw_bps - key_embedded_bps)`
     on BTC/ETH across Modes A/B/C, positive crypto swap on BOTH legs so Mode C never doubles a rebate!).
  5. FAIR BLIND ROSTER + ALL BASELINES (P0-2, P1-5): Evaluates `Talyon Standalone Edge v9.2 (5.5K Blind)`,
     all 6 Google Gemini models, and ALL baselines (`Always BUY`, `Always SELL`, `Always WAIT`, `EMA-20`,
     `RSI-14`) symmetrically under Guard OFF & Guard ON, with `Talyon v9 Master RL (650K Non-Blind Ref)`
     explicitly labeled as non-blind reference!
"""
from __future__ import annotations

import datetime as dt
import json
import math
import pathlib
import sys
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import broker_specs as bs  # noqa: E402

OUT_DIR = ROOT / "build" / "tradebench_v1"
REPORT_PATH = OUT_DIR / "margin_broker_stress_v1.json"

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
    FX/Metals/Indices charge 3x swap ONLY when crossing Wednesday 22:00 UTC; Crypto charges per 8h funding."""
    if ts_open <= 0 or ts_close <= ts_open:
        return 0.0
    if asset == "crypto":
        n_8h = (ts_close // 28800) - (ts_open // 28800)
        return float(max(0, n_8h)) / 3.0
    nights = 0.0
    d0 = (ts_open + 7200) // 86400
    d1 = (ts_close + 7200) // 86400
    for d_id in range(d0 + 1, d1 + 1):
        wd = dt.datetime.fromtimestamp(d_id * 86400 - 7200, tz=dt.timezone.utc).weekday()
        # Wednesday's triple charge already covers the weekend, so Saturday and Sunday are free (7 nights a week).
        nights += 3.0 if wd == 2 else (0.0 if wd >= 5 else 1.0)
    return nights


def _simulate_event_driven_margin(
    keys: list[dict[str, Any]],
    preds: dict[str, Any],
    tier: dict[str, Any],
    mode: dict[str, Any],
    use_margin_guard: bool,
    actual_api_usd: float = 0.0,
) -> dict[str, Any]:
    """Chronological event-driven multi-symbol concurrent margin simulator (`DEAD = DEAD` at 50% Stop-Out!)."""
    start_usd = float(tier["start_usd"])
    risk_pct = float(tier["risk_pct"])
    max_ml_risk = float(tier["max_minlot_risk_pct"])

    e_keys = sorted([k for k in keys if k.get("track", "E_blind_entry") == "E_blind_entry"], key=lambda k: int(k.get("ts", 0)))
    if not e_keys:
        return {"start_usd": start_usd, "end_usd_gross": start_usd, "gross_roi_pct": 0.0, "status": "NO_TRADES", "zero_margin_call_pass": False}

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
    signals_total = 0
    trades_exec = 0
    blocked_guard = 0
    tot_comm, tot_swap, tot_spr = 0.0, 0.0, 0.0
    cur_ls, max_ls = 0, 0
    worst_tr_usd = 0.0
    blown = False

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
        signals_total += 1

        sym = str(k.get("symbol", "EURUSD")).upper()
        spec = bs.get_spec(sym)
        min_sl = float(spec["min_sl_usd"])
        req_m_step = float(spec["min_lot_notional"]) / float(spec[mode["lev_key"]])
        steps = max(1, math.floor((eq * risk_pct) / min_sl))

        new_margin = steps * req_m_step
        cur_margin = sum(pos["used_margin"] for pos in open_pos)
        tot_margin = cur_margin + new_margin
        sl_cash = steps * min_sl
        notional = steps * float(spec["min_lot_notional"])

        # STRICTLY CAUSAL symmetric Pre-Trade Margin Guard (ZERO future `mae_cash` peek!)
        if use_margin_guard:
            causal_open_risk = sum(pos["sl_cash"] * 1.20 for pos in open_pos)
            worst_eq_sl = eq - sl_cash * 1.20 - causal_open_risk
            worst_ml = (worst_eq_sl / max(tot_margin, 1e-6)) * 100.0
            if tot_margin > eq * 0.30 or worst_ml < 250.0 or (sl_cash / max(eq, 1e-6)) > max_ml_risk:
                blocked_guard += 1
                continue

        # Order rejection for insufficient free margin (NOT a false margin call on healthy open trades!)
        est_open_mtm = sum(pos["sl_cash"] * 0.25 for pos in open_pos)
        if (eq - est_open_mtm) < tot_margin * 1.05:
            margin_rejects += 1
            continue

        # Realistic trade horizon matching `nv5` bar simulation (`16h` H1 / `48h` H4)
        ts_close = ts_open + int(spec["hold_sec"])
        comm_usd = (steps * float(spec["rt_comm_per_minlot"])) if mode["use_commission"] else 0.0

        # Deduct missing raw broker spread NOT already embedded in key returns (e.g., BTC 7.55 bps, ETH 4.50 bps)!
        missing_raw_bps = max(0.0, float(spec["raw_bps"]) - float(spec.get("key_embedded_bps", spec["raw_bps"])))
        p90_delta = max(0.0, float(spec["p90_bps"]) - float(spec["raw_bps"])) if mode["use_p90_delta"] else 0.0
        spike_extra = float(spec["p90_bps"]) * max(0.0, float(mode["spread_mult"]) - 1.0)
        retail_markup = float(spec["std_markup_bps"]) if mode["add_std_markup"] else 0.0
        extra_spr_usd = notional * ((missing_raw_bps + p90_delta + spike_extra + retail_markup) / 10000.0)

        nights = _rollover_nights_crossed(ts_open, ts_close, str(spec["asset"]))
        swap_bps = float(spec["swap_l_bps"]) if side == "BUY" else float(spec["swap_s_bps"])
        # Only multiply positive adverse swap carry under stress (never double a rebate!)
        s_mult = float(mode["swap_mult"]) if swap_bps > 0.0 else 1.0
        swap_usd = notional * (swap_bps / 10000.0) * nights * s_mult

        realized_r = base_r
        if mode["gap_shock_ts"] == "calendar_mid" and shock_lo <= ts_open <= shock_hi and realized_r < 0.0:
            realized_r = min(realized_r, -2.5)

        fees_usd = comm_usd + extra_spr_usd + swap_usd
        tot_comm += comm_usd; tot_swap += swap_usd; tot_spr += extra_spr_usd
        pnl_usd = realized_r * sl_cash - fees_usd
        # Post-entry realized trough estimate (used ONLY for post-trade stop-out check, NEVER inside pre-trade guard!)
        mae_cash = (max(0.0, -realized_r) * sl_cash if realized_r < 0 else 0.35 * sl_cash) + fees_usd

        trades_exec += 1
        open_pos.append({
            "ts_close": float(ts_close),
            "used_margin": new_margin,
            "sl_cash": sl_cash,
            "pnl_usd": pnl_usd,
            "mae_cash": mae_cash,
        })

        # Concurrent portfolio trough check across ALL open positions simultaneously
        agg_margin = sum(pos["used_margin"] for pos in open_pos)
        agg_mae = sum(pos["mae_cash"] for pos in open_pos)
        ml_trough = ((eq - agg_mae) / max(agg_margin, 1e-6)) * 100.0
        min_margin_level = min(min_margin_level, ml_trough)

        if ml_trough <= 100.0:
            margin_calls += 1
        if ml_trough <= 50.0:
            stop_outs += 1
            # MT4/MT5 forced stop-out: liquidate largest-losing open positions sequentially until ML > 50% or empty!
            open_pos.sort(key=lambda x: x["pnl_usd"])
            while open_pos:
                worst_p = open_pos.pop(0)
                liq_pnl = min(worst_p["pnl_usd"], -worst_p["mae_cash"])
                worst_tr_usd = min(worst_tr_usd, liq_pnl)
                eq = max(0.0, eq + liq_pnl)
                peak = max(peak, eq)
                max_dd_pct = max(max_dd_pct, (peak - eq) / max(peak, 1e-6) * 100.0)
                if not open_pos:
                    break
                rem_m = sum(pos["used_margin"] for pos in open_pos)
                rem_mae = sum(pos["mae_cash"] for pos in open_pos)
                if ((eq - rem_mae) / max(rem_m, 1e-6)) * 100.0 > 50.0:
                    break
            # Settle any surviving open positions cleanly at close and terminate wiped account (DEAD = DEAD!)
            _settle_closed(10**12)
            blown = True
            break

    if not blown and open_pos:
        _settle_closed(10**12)

    net_eq = max(0.0, eq - actual_api_usd)
    g_roi = round((eq - start_usd) / start_usd * 100.0, 1)
    n_roi = round((net_eq - start_usd) / start_usd * 100.0, 1)
    if g_roi == 0.0: g_roi = 0.0
    if n_roi == 0.0: n_roi = 0.0

    exec_rate = (trades_exec / float(signals_total)) if signals_total > 0 else 1.0
    locked_out = (signals_total >= 10) and (exec_rate < 0.25 or trades_exec < 10)
    if signals_total == 0:
        status = "NO_TRADES"
    elif blown or stop_outs > 0:
        status = "WIPED_STOP_OUT"
    elif margin_calls > 0:
        status = "DISQUALIFIED_MARGIN_CALL"
    elif locked_out:
        status = "INSUFFICIENT_CAPITAL_LOCKED"
    elif max_dd_pct >= 25.0:
        status = "WARN_HIGH_DD"
    else:
        status = "PASS_ZERO_MC"

    return {
        "start_usd": start_usd,
        "end_usd_gross": round(eq, 2),
        "gross_roi_pct": g_roi,
        "net_roi_actual_api_pct": n_roi,
        "actual_calls_api_usd": round(actual_api_usd, 4),
        "max_dd_pct": round(max_dd_pct, 1),
        "longest_loss_streak": max_ls,
        "worst_trade_usd": round(worst_tr_usd, 2),
        "signals_total": signals_total,
        "trades_executed": trades_exec,
        "execution_rate_pct": round(exec_rate * 100.0, 1),
        "blocked_by_margin_guard": blocked_guard,
        "margin_rejects": margin_rejects,
        "total_commission_usd": round(tot_comm, 2),
        "total_swap_usd": round(tot_swap, 2),
        "total_extra_spread_usd": round(tot_spr, 2),
        "margin_calls": margin_calls,
        "forced_stop_outs": stop_outs,
        "min_margin_level_pct": round(min(9999.0, max(0.0, min_margin_level)), 1),
        "status": status,
        "zero_margin_call_pass": (status == "PASS_ZERO_MC"),
    }


def _load_wf_resp(wf_resp_dir: pathlib.Path, slug: str) -> tuple[dict[str, str], str | None, bool]:
    merged = {}
    warn = None
    strict_flags = []
    for yr in (2021, 2022, 2023, 2024, 2025, 2026):
        p = wf_resp_dir / f"{slug}_{yr}.json"
        if p.exists():
            doc = json.loads(p.read_text(encoding="utf-8"))
            if doc.get("temporal_overlap_warning") and warn is None:
                warn = str(doc["temporal_overlap_warning"])
            if "strict_walk_forward" in doc:
                strict_flags.append(bool(doc["strict_walk_forward"]))
            for kid, val in doc.get("predictions", {}).items():
                merged[str(kid)] = val.get("answer", "WAIT") if isinstance(val, dict) else str(val)
    return merged, warn, (all(strict_flags) if strict_flags else True)


def main() -> None:
    wf_dir = ROOT / "build" / "tradebench_wf6yr"
    wf_key_p = wf_dir / "wf6yr_private_key.json"
    wf_resp_dir = wf_dir / "responses"
    if not wf_key_p.exists():
        print("Missing wf6yr_private_key.json")
        return

    wf_keys = json.loads(wf_key_p.read_text(encoding="utf-8"))["keys"]
    n_calls = len(wf_keys)

    # Load public snaps for canonical baselines
    snaps = {}
    for yr in (2021, 2022, 2023, 2024, 2025, 2026):
        pp = wf_dir / f"wf_pack_{yr}.json"
        if pp.exists():
            for it in json.loads(pp.read_text(encoding="utf-8")).get("items", []):
                snaps[it["id"]] = it["snap"]

    # 1. STRICTLY BLIND models + ALL canonical baselines!
    base_models: list[tuple[str, str, dict[str, Any], bool, str | None, bool]] = []
    for slug, disp in [
        ("talyon_standalone_edge_v92", "Talyon Standalone Edge v9.2 (5.5K Blind Purged WF)"),
        ("gemini_4_neon", "Google Gemini 4 Neon"),
        ("gemini_helium", "Google Gemini Helium"),
        ("gemini_4_carbon", "Google Gemini 4 Carbon"),
        ("gemini_4_hydrogen", "Google Gemini 4 Hydrogen"),
        ("gemini_orch_neon", "Google Orchestrator Neon"),
        ("gemini_orch_carbon", "Google Orchestrator Carbon"),
        ("claude_opus_5_6", "Anthropic Claude Opus 5.6"),
        ("claude_opus_5_5", "Anthropic Claude Opus 5.5"),
        ("claude_sonnet_5_6", "Anthropic Claude Sonnet 5.6"),
        ("claude_sonnet_5_5", "Anthropic Claude Sonnet 5.5"),
        ("claude_haiku_5_5", "Anthropic Claude Haiku 5.5"),
    ]:
        merged, warn, strict_wf = _load_wf_resp(wf_resp_dir, slug)
        if len(merged) == n_calls:
            base_models.append((disp, slug, merged, True, warn, strict_wf))

    base_models.append(("Baseline: Always BUY", "baseline", {k["id"]: "BUY" for k in wf_keys}, True, None, True))
    base_models.append(("Baseline: Always SELL", "baseline", {k["id"]: "SELL" for k in wf_keys}, True, None, True))
    base_models.append(("Baseline: Always WAIT", "baseline", {k["id"]: "WAIT" for k in wf_keys}, True, None, True))
    base_models.append(("Baseline: Classical EMA-20 Trend", "baseline", {k["id"]: bs.canonical_ema20_action(snaps.get(k["id"], {})) for k in wf_keys}, True, None, True))
    base_models.append(("Baseline: Classical RSI-14 MeanRev", "baseline", {k["id"]: bs.canonical_rsi14_action(snaps.get(k["id"], {})) for k in wf_keys}, True, None, True))

    # 2. Explicitly labeled Non-Blind Full-Feature Teacher Reference (650K `.npz`)
    v9_ckpts = {}
    for sym in ("BTCUSD", "ETHUSD", "GBPJPY", "SPX500"):
        np_p = ROOT / "build" / "tradebench" / f"oos_sigs_v9_{sym}.npz"
        if np_p.exists():
            with np.load(np_p) as zf:
                if "master_rl" in zf:
                    v9_ckpts[sym] = zf["master_rl"].astype(np.int32)
    if v9_ckpts:
        tal_ref = {}
        for k in wf_keys:
            arr = v9_ckpts.get(k["symbol"]); bi = int(k.get("bar_idx", -1))
            if arr is not None and 0 <= bi < len(arr):
                s = int(arr[bi]); tal_ref[k["id"]] = "BUY" if s == 1 else ("SELL" if s == -1 else "WAIT")
            else:
                tal_ref[k["id"]] = "WAIT"
        base_models.append(("Talyon v9 Master RL (650K Non-Blind Ref)", "talyon_edge", tal_ref, False, None, True))

    results: dict[str, Any] = {
        "benchmark": "Talyon-TradeBench v1.1 Track 6 — Causal Symmetric Multi-Symbol Margin & Swap Stress",
        "live_broker_specs": bs.BROKER_SPECS,
        "wf6yr_account_modes": {},
    }
    for mode in ACCOUNT_MODES:
        m_rows = []
        for mname, slug, mp, is_blind, warn, strict_wf in base_models:
            actual_api = bs.estimate_api_cost_usd(slug, n_calls=n_calls, mode="cached")
            t_off = {t["id"]: _simulate_event_driven_margin(wf_keys, mp, t, mode, False, actual_api) for t in bs.TIERS}
            t_on = {t["id"]: _simulate_event_driven_margin(wf_keys, mp, t, mode, True, actual_api) for t in bs.TIERS}
            m_rows.append({
                "model": mname,
                "slug": slug,
                "strictly_blind": is_blind,
                "strict_walk_forward": strict_wf,
                "temporal_overlap_warning": warn,
                "guard_off": t_off,
                "guard_on": t_on,
            })
        results["wf6yr_account_modes"][mode["id"]] = {"label": mode["label"], "rows": m_rows}

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    REPORT_PATH.write_text(json.dumps(results, indent=2), encoding="utf-8")
    rel_p = ROOT / "docs" / "releases" / "tradebench_v1_margin_stress_report.json"
    rel_p.parent.mkdir(parents=True, exist_ok=True)
    rel_p.write_text(json.dumps(results, indent=2), encoding="utf-8")

    print("=== TALYON-TRADEBENCH v1.1 TRACK 6 — CAUSAL SYMMETRIC MULTI-SYMBOL MARGIN & SWAP BENCHMARK ===")
    for mode in ACCOUNT_MODES:
        print(f"\n--- {mode['label']} ---")
        print(f"{'Model':<40} | {'$500 OFF (St/MC/ROI)':<24} | {'$500 ON (St/MC/Exec/ROI)':<28} | {'$5k ON (St/MC/ROI/Fees)':<30}")
        print("-" * 130)
        for r in results["wf6yr_account_modes"][mode["id"]]["rows"]:
            def _f(x: dict[str, Any], fees: bool = False, show_ex: bool = False) -> str:
                m_st = {
                    "PASS_ZERO_MC": "PASS", "WIPED_STOP_OUT": "WIPE", "WARN_HIGH_DD": "DD25",
                    "DISQUALIFIED_MARGIN_CALL": "MC_DQ", "INSUFFICIENT_CAPITAL_LOCKED": "LOCK", "NO_TRADES": "WAIT",
                }
                st = m_st.get(x["status"], x["status"][:5])
                ft = x["total_commission_usd"] + x["total_swap_usd"] + x["total_extra_spread_usd"]
                ex = f" {x['trades_executed']}/{x['signals_total']}" if show_ex else ""
                return f"{st:5s} MC={x['margin_calls']:<2d}{ex} {x['gross_roi_pct']:+5.1f}%" + (f" (${ft:.0f})" if fees else "")
            print(f"{r['model'][:40]:<40} | {_f(r['guard_off']['small_500']):<24} | {_f(r['guard_on']['small_500'], False, True):<28} | {_f(r['guard_on']['std_5000'], True):<30}")
    print(f"\nSaved Causal Symmetric Margin & Swap Report -> {REPORT_PATH} & {rel_p}")


if __name__ == "__main__":
    main()
