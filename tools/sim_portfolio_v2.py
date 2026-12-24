#!/usr/bin/env python3
"""Correlation-Aware Portfolio Risk Allocator & Auto-Tiered Hybrid Exit Simulation ($50 -> $5,000).

Directly mirrors Rust `crates/talyon-core/src/portfolio_risk.rs` (`PortfolioRiskAllocator` +
`select_hybrid_exit_mode`) on strictly unseen 2021-2026 walk-forward trade streams from ALL FOUR
verified PASS markets (`BTCUSD H1`, `ETHUSD H1`, `GBPJPY H1`, `AUDUSD H4`), tracking TRUE
simultaneous open-trade overlap so correlated BTC+ETH exposure is genuinely measured and capped!
"""
from __future__ import annotations

import json
import math
import sys
import time
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import sim_account_tiers as sat  # noqa: E402
import train_nexus_v5 as nv5  # noqa: E402

SEARCH_DIRS = [
    Path(r"C:\Users\Jordan\talyon\build\untouched"),
    Path(r"C:\Users\Jordan\talyon\build\kaggle\data\m1"),
    ROOT / "build" / "untouched",
    ROOT / "build" / "kaggle" / "data" / "m1",
]

CORR_PAIRS = {
    ("BTCUSD", "ETHUSD"): 0.85,
    ("EURJPY", "GBPJPY"): 0.84,
    ("AUDUSD", "GBPJPY"): 0.42,
    ("BTCUSD", "GBPJPY"): 0.28,
    ("ETHUSD", "GBPJPY"): 0.28,
    ("AUDUSD", "BTCUSD"): 0.30,
    ("AUDUSD", "ETHUSD"): 0.30,
}


def pair_corr(a: str, b: str) -> float:
    if a == b:
        return 1.0
    k = (a, b) if a < b else (b, a)
    return CORR_PAIRS.get(k, 0.12)


def allocate_correlated_risk(open_legs: list[tuple[str, bool, float]], sym: str, is_long: bool, base_pct: float, max_heat: float, min_pct: float = 0.35) -> float:
    """Exact mirror of Rust `PortfolioRiskAllocator::allocate_risk_pct` quadratic heat solver."""
    # Current heat^2
    h0_sq = 0.0
    for i, (sa, la, ra) in enumerate(open_legs):
        wa = ra if la else -ra
        for j, (sb, lb, rb) in enumerate(open_legs):
            wb = rb if lb else -rb
            h0_sq += wa * wb * (1.0 if i == j else pair_corr(sa, sb))
    s_new = 1.0 if is_long else -1.0
    cross = sum(s_new * (r if l else -r) * pair_corr(sym, s) for s, l, r in open_legs)
    h_full = math.sqrt(max(0.0, h0_sq + 2.0 * cross * base_pct + base_pct * base_pct))
    if h_full <= max_heat + 1e-9:
        return base_pct
    disc = cross * cross - (h0_sq - max_heat * max_heat)
    max_r = max(0.0, -cross + math.sqrt(disc)) if disc > 0.0 else 0.0
    trimmed = min(max_r, base_pct)
    return trimmed if trimmed >= min_pct else 0.0


def eval_hybrid_trade_r(ev: dict, equity: float, lots: float, lot_step: float) -> tuple[float, int]:
    """Mirror Rust `select_hybrid_exit_mode` + return `(net_r, bars_held)`."""
    sym = ev["sym"]
    legs = int(math.floor((lots + 1e-9) / lot_step))
    if sym in ("BTCUSD", "ETHUSD", "SOLUSD"):
        strat = "full_static"
    elif equity < 250.0:
        strat = "partial_50_be" if legs >= 2 else "ai_dynamic"
    else:
        strat = "ai_dynamic"
    r_out = sat.eval_trade_r(ev, strat, lots, lot_step)
    return r_out, max(1, min(ev["horizon"], len(ev["path"])))


def simulate_portfolio(events: list[dict], start_bal: float, base_risk_pct: float, use_corr_allocator: bool, use_hybrid_exits: bool):
    eq = start_bal
    peak = start_bal
    max_dd = 0.0
    taken = 0
    trimmed_cnt = 0
    blocked_heat = 0
    skipped_cap = 0
    # Active open trades: list of (close_ts, sym, is_long, risk_pct, pnl_usd)
    open_trades: list[tuple[int, str, bool, float, float]] = []
    max_heat = 4.5 if start_bal < 150.0 else (3.5 if start_bal < 1000.0 else 3.2)
    max_cap = 5.0 if start_bal < 250.0 else max(3.5, base_risk_pct + 1.0)

    def settle_before(now_ts: int):
        nonlocal eq, peak, max_dd, open_trades
        still = []
        closed = []
        for item in open_trades:
            if item[0] <= now_ts:
                closed.append(item)
            else:
                still.append(item)
        closed.sort(key=lambda x: x[0])
        for _, _, _, _, pnl in closed:
            eq = max(0.0, eq + pnl)
            if eq > peak:
                peak = eq
            dd = (peak - eq) / max(peak, 1e-6) * 100.0
            if dd > max_dd:
                max_dd = dd
        open_trades = still

    for ev in events:
        settle_before(ev["ts"])
        if eq <= start_bal * 0.15:
            break
        spec = sat.CONTRACT_SPECS[ev["sym"]]
        stop_usd = ev["risk_px"] * spec["dollars_per_unit"]
        margin_per_lot = (ev["entry"] * spec["dollars_per_unit"]) / spec["margin_lev"]
        max_lots_m = (eq * 0.70) / max(margin_per_lot, 1e-6)

        req_risk = base_risk_pct
        if use_corr_allocator:
            legs_now = [(s, l, r) for _, s, l, r, _ in open_trades]
            alloc_risk = allocate_correlated_risk(legs_now, ev["sym"], ev["is_long"], req_risk, max_heat)
            if alloc_risk <= 0.0:
                blocked_heat += 1
                continue
            if alloc_risk < req_risk - 1e-6:
                trimmed_cnt += 1
            eff_risk_target = alloc_risk
        else:
            eff_risk_target = req_risk

        raw_lots = (eq * (eff_risk_target / 100.0)) / max(stop_usd, 1e-6)
        stepped = math.floor(raw_lots / spec["lot_step"]) * spec["lot_step"]
        if stepped >= spec["min_lot"]:
            lots = min(stepped, math.floor(max_lots_m / spec["lot_step"]) * spec["lot_step"])
        else:
            min_r_pct = (spec["min_lot"] * stop_usd / eq) * 100.0
            if min_r_pct <= max_cap and spec["min_lot"] <= max_lots_m:
                lots = spec["min_lot"]
            else:
                skipped_cap += 1
                continue
        if lots < spec["min_lot"]:
            skipped_cap += 1
            continue

        actual_risk_pct = (lots * stop_usd / eq) * 100.0
        if use_hybrid_exits:
            r_out, bars_held = eval_hybrid_trade_r(ev, eq, lots, spec["lot_step"])
        else:
            r_out = sat.eval_trade_r(ev, "full_static", lots, spec["lot_step"])
            bars_held = max(1, min(ev["horizon"], len(ev["path"])))
        pnl_usd = r_out * (lots * stop_usd)
        tf_sec = 14400 if ev["sym"] == "AUDUSD" else 3600
        close_ts = ev["ts"] + bars_held * tf_sec
        open_trades.append((close_ts, ev["sym"], ev["is_long"], actual_risk_pct, pnl_usd))
        taken += 1

    settle_before(10**15)
    years = 5.5
    roi = (eq / start_bal - 1.0) * 100.0
    cagr = ((max(eq, 0.01) / start_bal) ** (1.0 / years) - 1.0) * 100.0
    calmar = cagr / max(max_dd, 1.0)
    return dict(
        start=start_bal, end=round(eq, 2), roi_pct=round(roi, 1),
        cagr_pct=round(cagr, 1), max_dd_pct=round(max_dd, 1), calmar=round(calmar, 2),
        taken=taken, trimmed=trimmed_cnt, blocked_heat=blocked_heat, skipped_cap=skipped_cap,
    )


def main():
    t0 = time.time()
    syms = ["BTCUSD", "ETHUSD", "GBPJPY", "AUDUSD"]
    events = []
    for sym in syms:
        f64 = nv5.find_f64_path(sym, SEARCH_DIRS)
        mp = ROOT / "data" / "models" / "markets" / f"{sym}.json"
        if f64 and mp.exists():
            evs = sat.replay_symbol_events(sym, f64, mp, first_year=2021)
            print(f"  Replayed {sym}: {len(evs)} strictly unseen 2021-2026 trades")
            events.extend(evs)
    events.sort(key=lambda e: e["ts"])
    print(f"Total 4-Market Verified PASS Portfolio Trades: {len(events)} ({time.time()-t0:.1f}s)\n")

    print("=" * 116)
    print("PORTFOLIO RISK ALLOCATOR ABLATION ($50 -> $5,000 | 4 Verified PASS Markets: BTC, ETH, GBPJPY, AUDUSD)")
    print("=" * 116)
    print(f"{'Account':>8} | {'Naive 2% Static':<31} | {'Corr+Hybrid 2% (Allocator)':<35} | {'DD Cut':>7} | {'Calmar':>12}")
    print("-" * 116)
    out = {}
    for bal in [50.0, 100.0, 250.0, 500.0, 1000.0, 2500.0, 5000.0]:
        naive = simulate_portfolio(events, bal, 2.0, use_corr_allocator=False, use_hybrid_exits=False)
        smart = simulate_portfolio(events, bal, 2.0, use_corr_allocator=True, use_hybrid_exits=True)
        agg = simulate_portfolio(events, bal, 3.0, use_corr_allocator=True, use_hybrid_exits=True)
        dd_cut = smart["max_dd_pct"] - naive["max_dd_pct"]
        print(
            f"${bal:>7,.0f} | ${naive['end']:>8,.2f} ({naive['roi_pct']:>+6.1f}%, DD {naive['max_dd_pct']:>4.1f}%) "
            f"| ${smart['end']:>8,.2f} ({smart['roi_pct']:>+6.1f}%, DD {smart['max_dd_pct']:>4.1f}%, trim={smart['trimmed']:>3}) "
            f"| {dd_cut:>+6.1f}% | {naive['calmar']:.2f} -> {smart['calmar']:.2f}"
        )
        out[str(int(bal))] = {"naive_2pct": naive, "corr_hybrid_2pct": smart, "corr_hybrid_3pct": agg}

    p_out = ROOT / "build" / "portfolio_v2_simulation.json"
    p_out.write_text(json.dumps(out, indent=2))
    print(f"\nSaved -> {p_out}")


if __name__ == "__main__":
    main()
