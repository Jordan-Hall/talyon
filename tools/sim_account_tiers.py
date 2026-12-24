#!/usr/bin/env python3
"""Real-Dollar Account Tier ($50 to $5,000), Lot-Size & Partial-Exit Simulator (Unseen 2021-2026).

Answers the exact practical question for small-to-medium traders:
  - What actually happens on $50, $100, $250, $500, $1,000, $2,500, and $5,000 accounts?
  - How do broker minimum lot sizes (`0.01` FX / `0.001` BTC micro / `0.01` ETH) and lot steps
    affect risk, skipped trades, compounding ROI %, and drawdown?
  - Which exit & partial strategy wins at each account size:
      1. `full_static`    : 100% static TP/SL
      2. `partial_50_be`  : 50% @ +1.0R + Move SL to BE + 50% Runner @ +2.5R (auto-falls back to full if lots < 2*step!)
      3. `partial_50_tr`  : 50% @ +1.0R + Move SL to BE + 50% Trailing Runner (0.75R trail)
      4. `tier_3_scale`   : 33% @ +1.0R / 33% @ +1.8R / 34% Runner @ +3.0R (when lots >= 3*step!)
      5. `ai_dynamic`     : Regime-flip + Monotonic BE/Trail + AI Runner Extension

Uses strictly causal bar-by-bar 2021-2026 unseen walk-forward trade streams from our
verified PASS portfolio (`BTCUSD H1`, `ETHUSD H1`, `AUDUSD H4`) plus optional WATCH FX/Index sleeves!
"""
from __future__ import annotations

import datetime as dt
import json
import math
import sys
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import train_per_market_mtf as pm  # noqa: E402
import train_nexus_v5 as nv5  # noqa: E402
import train_nexus_exits as nex  # noqa: E402

# Realistic retail CFD & micro-crypto contract specs (dollars per 1.0 price move per 1.0 lot)
# For JPY pairs, USD value per 1.0 JPY move per 100k lot ~ 100_000 / price (~$700-$900)
CONTRACT_SPECS = {
    "AUDUSD": dict(dollars_per_unit=100_000.0, min_lot=0.01, lot_step=0.01, margin_lev=30.0, label="FX 0.01 micro"),
    "EURJPY": dict(dollars_per_unit=666.0,     min_lot=0.01, lot_step=0.01, margin_lev=30.0, label="FX 0.01 micro"),
    "GBPJPY": dict(dollars_per_unit=666.0,     min_lot=0.01, lot_step=0.01, margin_lev=30.0, label="FX 0.01 micro"),
    "BTCUSD": dict(dollars_per_unit=1.0,       min_lot=0.001, lot_step=0.001, margin_lev=10.0, label="BTC 0.001 micro"),
    "ETHUSD": dict(dollars_per_unit=1.0,       min_lot=0.01, lot_step=0.01, margin_lev=10.0, label="ETH 0.01 micro"),
    "SPX500": dict(dollars_per_unit=1.0,       min_lot=0.10, lot_step=0.10, margin_lev=20.0, label="SPX 0.1 CFD"),
}

ACCOUNT_TIERS = [50.0, 100.0, 250.0, 500.0, 1000.0, 2500.0, 5000.0]


def replay_symbol_events(sym: str, f64_path: Path, model_path: Path, first_year: int = 2021):
    """Collect chronological strictly-unseen 2021-2026 trade trajectories (with full intrabar path)."""
    mj = json.loads(model_path.read_text())
    tf_min = int(mj["decision_tf_min"])
    horizon = int(mj["horizon_bars"])
    sl_m = float(mj["sl_mult"])
    tp_m = float(mj["tp_mult"])
    train_years = 3 if tf_min <= 15 else (6 if tf_min <= 60 else 10)
    d = nex.build_ohlc_with_features(f64_path, tf_min, horizon, sl_m, tp_m)
    X, seq, Y, ts, fv, spr, bar_idx = d["X"], d["seq"], d["Y"], d["ts"], d["fwd_vol"], d["spr"], d["bar_idx"]
    last_year = dt.datetime.fromtimestamp(int(ts[-1]), tz=dt.timezone.utc).year
    step_bars = max(4, (horizon * 3) // 4)

    events = []
    for year in range(first_year, last_year + 1):
        tr_start = pm.year_ts(year - 1 - train_years)
        v0, t0, t1 = pm.year_ts(year - 1), pm.year_ts(year), pm.year_ts(year + 1)
        tr = (ts >= tr_start) & (ts < v0)
        va = (ts >= v0) & (ts < t0)
        un = (ts >= t0) & (ts < t1)
        if tr.sum() < 400 or va.sum() < 150 or un.sum() < 100:
            continue

        mean, std, Xn, Vn, Un = nv5.symmetric_standardize(X[tr], X[va], X[un], nv5.MTF_SIGN_MASK)
        if len(Xn) > 16000:
            stride = max(2, len(Xn) // 16000)
            idx_s = np.arange(0, len(Xn), stride)
            Xn_tr, seq_tr_s, Y_tr_s, fv_tr_s = Xn[idx_s], seq[tr][idx_s], Y[tr][idx_s], fv[tr][idx_s]
        else:
            Xn_tr, seq_tr_s, Y_tr_s, fv_tr_s = Xn, seq[tr], Y[tr], fv[tr]

        members = []
        for si in range(2):
            m, temp = nv5.train_single_nexus_v5(
                Xn_tr, seq_tr_s, Y_tr_s, fv_tr_s, Vn, seq[va], Y[va], fv[va],
                epochs=10, seed=100 * si + year, use_temporal=True,
            )
            members.append((m, temp))

        pv_val, vv_val, _ = nv5.predict_ensemble_elastic(members, Vn, seq[va], nv5.MTF_SIGN_MASK, 0.35)
        pt, gt, vmax = nv5.pick_thresholds_v5(pv_val, vv_val, spr[va], d["lr"][va], d["sr"][va], step_bars)

        pv_un, vv_un, _ = nv5.predict_ensemble_elastic(members, Un, seq[un], nv5.MTF_SIGN_MASK, 0.35)
        pv_un_g = nv5.apply_vol_gate_v5(pv_un, vv_un, spr[un], vmax)

        part = np.sort(pv_un_g, axis=1)
        pred = pv_un_g.argmax(axis=1)
        called = (part[:, -1] >= pt) & ((part[:, -1] - part[:, -2]) >= gt) & (pred != 2)

        b_un = bar_idx[un]
        pos_of_bar = {int(b_un[k]): k for k in range(len(b_un))}
        i = 0
        while i < len(pv_un_g):
            if not called[i]:
                i += 1
                continue
            b0 = int(b_un[i])
            if b0 + horizon * 2 >= d["nb"]:
                break
            is_long = bool(pred[i] == 0)
            entry = float(d["c"][b0])
            sc0 = float(max(d["scale"][b0], 1e-9))
            risk_px = sl_m * sc0
            sp0 = float(d["sp_b"][b0])
            cost_r = sp0 / risk_px
            tp_r = tp_m / sl_m
            # Store compact bar path (up to 2*horizon bars) for fast exact multi-strategy replay!
            path = []
            for step in range(1, min(horizon * 2, d["nb"] - 1 - b0) + 1):
                bj = b0 + step
                loc = pos_of_bar.get(bj)
                p_our = float(pv_un_g[loc, 0 if is_long else 1]) if loc is not None else 0.33
                p_opp = float(pv_un_g[loc, 1 if is_long else 0]) if loc is not None else 0.33
                path.append((float(d["h"][bj]), float(d["l"][bj]), float(d["c"][bj]), p_our, p_opp))

            events.append(dict(
                ts=int(ts[un][i]), year=year, sym=sym, is_long=is_long,
                entry=entry, risk_px=risk_px, cost_r=cost_r, tp_r=tp_r,
                horizon=horizon, path=path,
            ))
            next_bar = b0 + step_bars
            while i < len(pv_un_g) and int(b_un[i]) < next_bar:
                i += 1
    return events


def eval_trade_r(ev: dict, strat: str, lots: float, lot_step: float) -> float:
    """Compute exact net R realized on trade `ev` under `strat`, respecting broker `lot_step`!"""
    is_long = ev["is_long"]
    entry = ev["entry"]
    risk = ev["risk_px"]
    cost_r = ev["cost_r"]
    tp_r = ev["tp_r"]
    horizon = ev["horizon"]
    path = ev["path"]

    legs = int(math.floor((lots + 1e-9) / lot_step))
    eff_strat = strat
    if strat in ("partial_50_be", "partial_50_tr") and legs < 2:
        eff_strat = "full_static"  # Micro 0.01 lot cannot split -> graceful single-lot fallback!
    elif strat == "tier_3_scale" and legs < 3:
        eff_strat = "partial_50_be" if legs >= 2 else "full_static"

    sl = entry - risk if is_long else entry + risk
    tp = entry + tp_r * risk if is_long else entry - tp_r * risk

    # Helper for single-leg full_static or ai_dynamic
    if eff_strat in ("full_static", "ai_dynamic"):
        mfe_r = 0.0
        extended = False
        limit = len(path) if eff_strat == "ai_dynamic" else min(horizon, len(path))
        for step_idx in range(limit):
            hj, lj, cj, p_our, p_opp = path[step_idx]
            step = step_idx + 1
            if is_long:
                if lj <= sl: return (sl - entry) / risk - cost_r
                if hj >= tp: return (tp - entry) / risk - cost_r
                mfe_r = max(mfe_r, (hj - entry) / risk - cost_r)
                ur = (cj - entry) / risk - cost_r
            else:
                if hj >= sl: return (entry - sl) / risk - cost_r
                if lj <= tp: return (entry - tp) / risk - cost_r
                mfe_r = max(mfe_r, (entry - lj) / risk - cost_r)
                ur = (entry - cj) / risk - cost_r
            if step >= horizon and not extended:
                return ur
            if eff_strat == "ai_dynamic":
                if step >= 2 and p_opp >= 0.48 and (p_opp - p_our) >= 0.12:
                    return ur
                if ur >= 1.15 and p_our >= 0.45:
                    cand = (cj - 0.65 * risk) if is_long else (cj + 0.65 * risk)
                    if (is_long and cand > sl and cand < cj) or ((not is_long) and cand < sl and cand > cj):
                        sl = cand
                    new_tp = (entry + 3.0 * risk) if is_long else (entry - 3.0 * risk)
                    if (is_long and new_tp > tp) or ((not is_long) and new_tp < tp):
                        tp = new_tp; extended = True
                elif ur >= 0.90 or mfe_r >= 0.90:
                    be = (entry + 0.05 * risk) if is_long else (entry - 0.05 * risk)
                    if (is_long and be > sl and be < cj) or ((not is_long) and be < sl and be > cj):
                        sl = be
        return ur if path else 0.0

    # Multi-leg partials (exact quantized broker lot splits!)
    if eff_strat in ("partial_50_be", "partial_50_tr"):
        leg1_lots = math.floor(legs * 0.5) * lot_step
        leg2_lots = lots - leg1_lots
        w1 = leg1_lots / lots
        w2 = leg2_lots / lots
        tp1 = entry + 1.0 * risk if is_long else entry - 1.0 * risk
        tp2 = entry + 2.5 * risk if is_long else entry - 2.5 * risk
        hit1 = False
        realized = 0.0
        for step_idx in range(len(path)):
            hj, lj, cj, p_our, p_opp = path[step_idx]
            step = step_idx + 1
            if is_long:
                if lj <= sl:
                    rem_w = w2 if hit1 else 1.0
                    return realized + rem_w * ((sl - entry) / risk - cost_r)
                if (not hit1) and hj >= tp1:
                    realized += w1 * (1.0 - cost_r)
                    hit1 = True
                    sl = max(sl, entry + 0.05 * risk)  # Move runner SL to BE + 0.05R!
                if hit1 and hj >= tp2:
                    return realized + w2 * (2.5 - cost_r)
                ur = (cj - entry) / risk - cost_r
            else:
                if hj >= sl:
                    rem_w = w2 if hit1 else 1.0
                    return realized + rem_w * ((entry - sl) / risk - cost_r)
                if (not hit1) and lj <= tp1:
                    realized += w1 * (1.0 - cost_r)
                    hit1 = True
                    sl = min(sl, entry - 0.05 * risk)
                if hit1 and lj <= tp2:
                    return realized + w2 * (2.5 - cost_r)
                ur = (entry - cj) / risk - cost_r
            if hit1 and eff_strat == "partial_50_tr":
                cand = (cj - 0.75 * risk) if is_long else (cj + 0.75 * risk)
                if (is_long and cand > sl and cand < cj) or ((not is_long) and cand < sl and cand > cj):
                    sl = cand
            if step >= horizon and not hit1:
                return ur
        rem_w = w2 if hit1 else 1.0
        return realized + rem_w * ur

    # 3-tier scale-out: 33% @ 1.0R / 33% @ 1.8R / 34% @ 3.0R
    l1 = max(1, legs // 3) * lot_step
    l2 = max(1, legs // 3) * lot_step
    l3 = max(lot_step, lots - l1 - l2)
    tot_l = l1 + l2 + l3
    w1, w2, w3 = l1 / tot_l, l2 / tot_l, l3 / tot_l
    t1 = entry + (1.0 if is_long else -1.0) * risk
    t2 = entry + (1.8 if is_long else -1.8) * risk
    t3 = entry + (3.0 if is_long else -3.0) * risk
    h1 = h2 = False
    realized = 0.0
    for step_idx in range(len(path)):
        hj, lj, cj, _, _ = path[step_idx]
        step = step_idx + 1
        if is_long:
            if lj <= sl:
                rem = (w3 if h2 else (w2 + w3 if h1 else 1.0))
                return realized + rem * ((sl - entry) / risk - cost_r)
            if (not h1) and hj >= t1:
                realized += w1 * (1.0 - cost_r); h1 = True; sl = max(sl, entry + 0.05 * risk)
            if h1 and (not h2) and hj >= t2:
                realized += w2 * (1.8 - cost_r); h2 = True; sl = max(sl, entry + 0.80 * risk)
            if h2 and hj >= t3:
                return realized + w3 * (3.0 - cost_r)
            ur = (cj - entry) / risk - cost_r
        else:
            if hj >= sl:
                rem = (w3 if h2 else (w2 + w3 if h1 else 1.0))
                return realized + rem * ((entry - sl) / risk - cost_r)
            if (not h1) and lj <= t1:
                realized += w1 * (1.0 - cost_r); h1 = True; sl = min(sl, entry - 0.05 * risk)
            if h1 and (not h2) and lj <= t2:
                realized += w2 * (1.8 - cost_r); h2 = True; sl = min(sl, entry - 0.80 * risk)
            if h2 and lj <= t3:
                return realized + w3 * (3.0 - cost_r)
            ur = (entry - cj) / risk - cost_r
        if step >= horizon and not h1:
            return ur
    rem = (w3 if h2 else (w2 + w3 if h1 else 1.0))
    return realized + rem * ur


def simulate_account(events: list[dict], start_bal: float, risk_mode: str, risk_param: float, strat: str, max_risk_cap_pct: float = 5.0):
    eq = start_bal
    peak = start_bal
    max_dd_pct = 0.0
    taken = 0
    skipped_cap = 0
    partial_elig = 0
    ruined = False
    wins = 0

    for ev in events:
        if eq <= start_bal * 0.15:
            ruined = True
            break
        spec = CONTRACT_SPECS[ev["sym"]]
        stop_usd_per_lot = ev["risk_px"] * spec["dollars_per_unit"]
        notional_per_lot = ev["entry"] * spec["dollars_per_unit"]
        margin_per_lot = notional_per_lot / spec["margin_lev"]
        max_lots_margin = (eq * 0.70) / max(margin_per_lot, 1e-6)

        if risk_mode == "fixed_lot":
            lots = min(risk_param, math.floor(max_lots_margin / spec["lot_step"]) * spec["lot_step"])
            if lots < spec["min_lot"]:
                skipped_cap += 1
                continue
        else:
            risk_usd = eq * (risk_param / 100.0)
            raw_lots = risk_usd / max(stop_usd_per_lot, 1e-6)
            stepped = math.floor(raw_lots / spec["lot_step"]) * spec["lot_step"]
            if stepped >= spec["min_lot"]:
                lots = min(stepped, math.floor(max_lots_margin / spec["lot_step"]) * spec["lot_step"])
            else:
                min_risk_pct = (spec["min_lot"] * stop_usd_per_lot / eq) * 100.0
                if min_risk_pct <= max_risk_cap_pct and spec["min_lot"] <= max_lots_margin:
                    lots = spec["min_lot"]
                else:
                    skipped_cap += 1
                    continue

        if lots < spec["min_lot"]:
            skipped_cap += 1
            continue

        if lots + 1e-9 >= 2.0 * spec["lot_step"]:
            partial_elig += 1
        r_out = eval_trade_r(ev, strat, lots, spec["lot_step"])
        pnl_usd = r_out * (lots * stop_usd_per_lot)
        eq = max(0.0, eq + pnl_usd)
        taken += 1
        if pnl_usd > 0:
            wins += 1
        if eq > peak:
            peak = eq
        dd = (peak - eq) / max(peak, 1e-6) * 100.0
        if dd > max_dd_pct:
            max_dd_pct = dd

    years = 5.5  # 2021-01 to mid-2026
    roi_pct = (eq / start_bal - 1.0) * 100.0
    cagr_pct = ((max(eq, 0.01) / start_bal) ** (1.0 / years) - 1.0) * 100.0 if not ruined else -100.0
    return dict(
        start_bal=start_bal, end_bal=round(eq, 2), roi_pct=round(roi_pct, 1),
        cagr_pct=round(cagr_pct, 1), max_dd_pct=round(max_dd_pct, 1),
        taken=taken, skipped_cap=skipped_cap,
        partial_elig_pct=round(partial_elig / max(taken, 1) * 100.0, 1),
        win_rate=round(wins / max(taken, 1) * 100.0, 1),
        ruined=ruined,
    )


def main():
    search_dirs = [
        Path(r"C:\Users\Jordan\talyon\build\untouched"),
        Path(r"C:\Users\Jordan\talyon\build\kaggle\data\m1"),
    ]
    models_dir = ROOT / "data" / "models" / "markets"
    pass_syms = ["BTCUSD", "ETHUSD", "AUDUSD"]
    print("=" * 105)
    print("TALYON REAL-DOLLAR ACCOUNT TIER ($50 -> $5,000), LOT-SIZE & PARTIAL-EXIT BENCHMARK (2021-2026 UNSEEN)")
    print("=" * 105)

    all_events = []
    for sym in pass_syms:
        f64 = nv5.find_f64_path(sym, search_dirs)
        mp = models_dir / f"{sym}.json"
        evs = replay_symbol_events(sym, f64, mp)
        print(f"  replayed {sym:<7}: {len(evs):>4} strictly unseen trades (2021-2026)", flush=True)
        all_events.extend(evs)
    all_events.sort(key=lambda e: e["ts"])
    print(f"  total chronological verified portfolio trades: {len(all_events)}\n", flush=True)

    strats = ["full_static", "partial_50_be", "partial_50_tr", "tier_3_scale", "ai_dynamic"]
    sizing_modes = [
        ("risk_1pct", "frac", 1.0),
        ("risk_2pct", "frac", 2.0),
        ("risk_3pct", "frac", 3.0),
        ("fixed_min", "fixed_lot", 0.01),
    ]

    results = {}
    for bal in ACCOUNT_TIERS:
        results[str(int(bal))] = {}
        print(f"--- ACCOUNT ${bal:,.0f} ---")
        for sname, rmode, rparam in sizing_modes:
            results[str(int(bal))][sname] = {}
            for st in strats:
                if sname == "fixed_min" and st != "full_static":
                    continue
                res = simulate_account(all_events, bal, rmode, rparam, st, max_risk_cap_pct=5.0)
                results[str(int(bal))][sname][st] = res
                if sname in ("risk_2pct", "fixed_min") or st in ("full_static", "partial_50_be", "partial_50_tr"):
                    print(
                        f"  {sname:<9} | {st:<14} | ${bal:>5,.0f} -> ${res['end_bal']:>9,.2f} "
                        f"({res['roi_pct']:>+7.1f}%, CAGR {res['cagr_pct']:>+5.1f}%) | MaxDD {res['max_dd_pct']:>5.1f}% "
                        f"| {res['taken']:>3}t (skip {res['skipped_cap']:>3}) | partials {res['partial_elig_pct']:>5.1f}% "
                        f"{'RUINED!' if res['ruined'] else ''}",
                        flush=True,
                    )

    out_p = ROOT / "build" / "account_tier_simulation.json"
    out_p.parent.mkdir(parents=True, exist_ok=True)
    out_p.write_text(json.dumps(results, indent=2))
    print(f"\nSaved full $50-$5,000 simulation -> {out_p}")


if __name__ == "__main__":
    main()
