#!/usr/bin/env python3
"""Per-Market Multi-Year 7-Timeframe Strategy Discovery & Low-Capacity Trainer.

Trains & validates a DEDICATED model for each market separately using multi-year real tick
archives (2019-2026) across ALL 7 strictly causal resolutions simultaneously:
  1. Ticks (tick rate, 1m/5m uptick-downtick imbalance, tick efficiency, real live spread)
  2. 1m  raw price candles
  3. 5m  raw price candles
  4. 15m raw price candles
  5. 1h  raw price candles (strictly causal running/closed bar up to t)
  6. 4h  raw price candles (strictly causal running/closed bar up to t)
  7. 1d  raw price candles (strictly causal running/closed bar up to t)

ZERO lagging textbook indicators (no RSI, EMA, MACD, VWAP, FVG).
ZERO calendar/month/day/hour features — evaluated on strictly unseen YEARS / MONTHS / WEEKS / DAYS:
  - Train:  < 2025-01-01 (up to 6 full years: 2019-2024)
  - Val:    2025-01-01 .. 2025-12-31 (1 full unseen year = 12 unseen months)
  - UNSEEN: >= 2026-01-01 (10.5 strictly unseen months = ~45 unseen weeks = ~220 unseen days)
  (Symbols with shorter history, e.g. UK100, fall back cleanly to strict 60/20/20 chronological split.)

For EVERY market, compares "Less Understanding" (Sparse L1 Linear, Ridge Linear, Explicit Shallow Rules)
vs Compact Bottleneck MLP vs Deep MLP, prints the exact discovered per-market strategies, and
exports the winning per-market model JSON.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import math
import warnings
from pathlib import Path

import numpy as np
from sklearn.linear_model import LogisticRegression
from sklearn.tree import DecisionTreeClassifier

warnings.filterwarnings("ignore")

# Reuse exact 7-TF feature builder & simulator from discover_mtf_spot_strategies.py
import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
import discover_mtf_spot_strategies as mtf  # noqa: E402


def evaluate_model_on_splits(vp, up, vy, uy, vts, uts, vlr, vsr, ulr, usr, sym: str, cooldown: int):
    vll = float(-np.log(np.maximum(vp[np.arange(len(vy)), vy], 1e-12)).mean())
    ull = float(-np.log(np.maximum(up[np.arange(len(uy)), uy], 1e-12)).mean())
    vsym = np.full(len(vy), sym, dtype=object)
    usym = np.full(len(uy), sym, dtype=object)

    # Strictly honest threshold selection on VAL ONLY (2025), then evaluated ONCE on UNSEEN (2026)
    best_thr = (0.42, 0.06)
    best_score = -1e9
    best_vst = None
    for pt, gt in [(0.36, 0.03), (0.38, 0.04), (0.40, 0.05), (0.42, 0.06), (0.45, 0.08), (0.48, 0.10)]:
        part = np.sort(vp, axis=1)
        pred = vp.argmax(axis=1)
        call = (part[:, -1] >= pt) & ((part[:, -1] - part[:, -2]) >= gt) & (pred != 2)
        vst = mtf.sim_signals(pred, call, vts, vsym, vlr, vsr, cooldown)
        if vst["calls"] >= 25:
            # Prefer smooth risk-adjusted expectancy with positive unseen-month breadth
            m_ratio = vst["months_pos"][0] / max(vst["months_pos"][1], 1)
            score = (vst["net_r"] / max(vst["max_dd"], 4.0)) * (0.5 + m_ratio)
            if score > best_score:
                best_score = score
                best_thr = (pt, gt)
                best_vst = vst

    pt, gt = best_thr
    part = np.sort(up, axis=1)
    pred = up.argmax(axis=1)
    call = (part[:, -1] >= pt) & ((part[:, -1] - part[:, -2]) >= gt) & (pred != 2)
    ust = mtf.sim_signals(pred, call, uts, usym, ulr, usr, cooldown)
    return vll, ull, best_thr, best_vst, ust


def year_ts(year: int) -> int:
    return int(dt.datetime(year, 1, 1, tzinfo=dt.timezone.utc).timestamp())


def fit_linear(kind: str, Xn, ty, Vn, vy):
    """The same C search the exported model uses: best validation log-loss wins."""
    grid = [0.001, 0.003, 0.01, 0.03] if kind == "l1" else [0.0005, 0.003, 0.02, 0.1]
    best = None
    for C in grid:
        if kind == "l1":
            clf = LogisticRegression(C=C, solver="saga", l1_ratio=1.0, max_iter=250, random_state=42)
        else:
            clf = LogisticRegression(C=C, solver="lbfgs", max_iter=300, random_state=42)
        clf.fit(Xn, ty)
        vp = clf.predict_proba(Vn)
        vll = float(-np.log(np.maximum(vp[np.arange(len(vy)), vy], 1e-12)).mean())
        if best is None or vll < best[0]:
            best = (vll, clf, vp)
    return best[1], best[2]


def walk_forward(kind: str, X, Y, lr_, sr_, ts, sym: str, cooldown: int, first_year: int):
    """Rolling yearly walk-forward of the whole training procedure.

    For each test year Y: fit on everything before Y-1, pick C and the call
    thresholds on year Y-1 only, then trade year Y once. Nothing from Y or later
    is ever seen while choosing. The last fold (train < 2025, pick on 2025,
    trade 2026) is exactly the model that ships.
    """
    last_year = dt.datetime.fromtimestamp(int(ts[-1]), tz=dt.timezone.utc).year
    folds = []
    for year in range(first_year, last_year + 1):
        v0, t0, t1 = year_ts(year - 1), year_ts(year), year_ts(year + 1)
        m_tr, m_va, m_te = ts < v0, (ts >= v0) & (ts < t0), (ts >= t0) & (ts < t1)
        if m_tr.sum() < 1500 or m_va.sum() < 500 or m_te.sum() < 300:
            continue
        tx, ty = X[m_tr], Y[m_tr]
        mean = tx.mean(axis=0)
        std = np.maximum(tx.std(axis=0), 1e-3)
        Xn, Vn, Un = (tx - mean) / std, (X[m_va] - mean) / std, (X[m_te] - mean) / std
        vy, uy = Y[m_va], Y[m_te]
        clf, vp = fit_linear(kind, Xn, ty, Vn, vy)
        up = clf.predict_proba(Un)
        _, _, thr, _, ust = evaluate_model_on_splits(
            vp, up, vy, uy, ts[m_va], ts[m_te], lr_[m_va], sr_[m_va], lr_[m_te], sr_[m_te], sym, cooldown
        )
        folds.append(dict(
            label=str(year), calls=int(ust["calls"]), net_r=round(float(ust["net_r"]), 2),
            pf=round(float(ust["pf"]), 3), gross_win=round(float(ust["gross_win"]), 3),
            gross_loss=round(float(ust["gross_loss"]), 3), win_rate=round(float(ust["wr"]), 4),
            gate_prob=thr[0], gate_gap=thr[1],
        ))
        print(f"    walk-forward {year}: {ust['calls']:>4}t {ust['net_r']:>+7.1f}R PF={ust['pf']:.2f}")
    return folds


def gate(calls: int, pf: float, net_r: float, months_pos, folds) -> tuple[bool, str]:
    """Mirror of talyon-core market_models::evidence_gate (keep the two in step)."""
    MIN_CALLS, MIN_PF = 50, 1.10
    if folds:
        calls = sum(f["calls"] for f in folds)
        gw = sum(f["gross_win"] for f in folds)
        gl = sum(f["gross_loss"] for f in folds)
        net_r = sum(f["net_r"] for f in folds)
        pf = gw / gl if gl > 1e-9 else (9.99 if gw > 0 else 0.0)
        up, total = sum(1 for f in folds if f["net_r"] > 0), len(folds)
        breadth = (up, total, 3 * up >= 2 * total, "years")
    elif len(months_pos) >= 2 and months_pos[1] > 0:
        breadth = (months_pos[0], months_pos[1], 2 * months_pos[0] >= months_pos[1], "months")
    else:
        breadth = None
    if calls < MIN_CALLS:
        return False, f"made only {calls} unseen trades (needs {MIN_CALLS})"
    if net_r <= 0 or pf < 1.0:
        return False, f"lost money on unseen data ({net_r:+.1f}R, PF {pf:.2f})"
    if pf < MIN_PF:
        return False, f"edge too thin (PF {pf:.2f}, needs {MIN_PF:.2f})"
    if breadth and not breadth[2]:
        return False, f"profitable in only {breadth[0]} of {breadth[1]} unseen {breadth[3]}"
    return True, f"passed: {calls} trades, {net_r:+.1f}R, PF {pf:.2f}"


def export_per_market_json(
    sym: str, cand: dict, mean: np.ndarray, std: np.ndarray,
    decision_tf: int, horizon: int, sl_mult: float, tp_mult: float,
    n_train: int, n_val: int, n_unseen: int, ubase: float,
):
    ust = cand["ust"]
    payload = {
        "symbol": sym,
        "schema": "talyon-mtf-7tf-v1",
        "feature_names": mtf.FEATURE_NAMES,
        "decision_tf_min": decision_tf,
        "horizon_bars": horizon,
        "sl_mult": sl_mult,
        "tp_mult": tp_mult,
        "gate_prob": cand["thr"][0],
        "gate_gap": cand["thr"][1],
        "model_name": cand["name"],
        "kind": cand["kind"],
        "active_features": cand["nf"],
        "params": cand["npar"],
        "mean": [round(float(v), 6) for v in mean],
        "std": [round(float(v), 6) for v in std],
        "weights": cand.get("weights", []),
        "bias": cand.get("bias", []),
        "samples_train": n_train,
        "samples_val": n_val,
        "samples_unseen": n_unseen,
        "unseen_logloss": round(float(cand["ull"]), 6),
        "baseline_logloss": round(float(ubase), 6),
        "unseen_calls": ust["calls"],
        "unseen_win_rate": round(float(ust["wr"]), 4),
        "unseen_net_r": round(float(ust["net_r"]), 2),
        "unseen_pf": round(float(ust["pf"]), 3),
        "unseen_max_dd": round(float(ust["max_dd"]), 2),
        "unseen_months_pos": list(ust["months_pos"]),
        "unseen_weeks_pos": list(ust["weeks_pos"]),
        "unseen_days_pos": list(ust["days_pos"]),
    }
    return payload


def run_single_market(fp: Path, decision_tf: int, horizon: int, sl_mult: float, tp_mult: float, out_dir: Path | None,
                      wf_from: int | None = None):
    sym = fp.stem
    res = mtf.build_symbol_dataset(fp, decision_tf, horizon, sl_mult, tp_mult)
    if res is None:
        print(f"SKIP {sym}: insufficient bars")
        return None
    X, Y, lr_, sr_, ts = res

    val_ts = int(dt.datetime(2025, 1, 1, tzinfo=dt.timezone.utc).timestamp())
    test_ts = int(dt.datetime(2026, 1, 1, tzinfo=dt.timezone.utc).timestamp())

    m_tr = ts < val_ts
    m_va = (ts >= val_ts) & (ts < test_ts)
    m_te = ts >= test_ts
    split_label = "Train 2019-24 | Val 2025 | UNSEEN 2026"
    if m_tr.sum() < 1500 or m_va.sum() < 500 or m_te.sum() < 500:
        n = len(ts)
        c1, c2 = int(n * 0.60), int(n * 0.80)
        m_tr = np.zeros(n, dtype=bool); m_tr[:c1] = True
        m_va = np.zeros(n, dtype=bool); m_va[c1:c2] = True
        m_te = np.zeros(n, dtype=bool); m_te[c2:] = True
        d0 = dt.datetime.fromtimestamp(int(ts[0]), tz=dt.timezone.utc).strftime("%Y-%m-%d")
        d1 = dt.datetime.fromtimestamp(int(ts[c1]), tz=dt.timezone.utc).strftime("%Y-%m-%d")
        d2 = dt.datetime.fromtimestamp(int(ts[c2]), tz=dt.timezone.utc).strftime("%Y-%m-%d")
        d3 = dt.datetime.fromtimestamp(int(ts[-1]), tz=dt.timezone.utc).strftime("%Y-%m-%d")
        split_label = f"60/20/20 ({d0}..{d1} | {d1}..{d2} | UNSEEN {d2}..{d3})"

    tx, ty, tlr, tsr = X[m_tr], Y[m_tr], lr_[m_tr], sr_[m_tr]
    vx, vy, vlr, vsr, vts = X[m_va], Y[m_va], lr_[m_va], sr_[m_va], ts[m_va]
    ux, uy, ulr, usr, uts = X[m_te], Y[m_te], lr_[m_te], sr_[m_te], ts[m_te]

    mean = tx.mean(axis=0).astype(np.float64)
    std = np.maximum(tx.std(axis=0).astype(np.float64), 1e-3)
    Xn = (tx - mean) / std
    Vn = (vx - mean) / std
    Un = (ux - mean) / std

    priors = np.bincount(ty, minlength=3).astype(np.float64) / len(ty)
    vbase = float(-np.log(np.maximum(priors[vy], 1e-12)).mean())
    ubase = float(-np.log(np.maximum(priors[uy], 1e-12)).mean())
    cooldown = max(6, horizon // 2)

    print(f"\n==================== {sym} ({mtf.ASSET_CLASS.get(sym, 'Index')}) | {split_label} ====================")
    print(f"Samples: train={len(tx):,} | val={len(vx):,} | UNSEEN={len(ux):,} | base ll: val={vbase:.4f}, unseen={ubase:.4f}")

    cands = []

    # 1) Sparse L1 Linear (Least Understanding — auto-prunes weak timeframes)
    best_l1 = None
    for C in [0.001, 0.003, 0.01, 0.03]:
        clf = LogisticRegression(C=C, solver="saga", l1_ratio=1.0, max_iter=250, random_state=42)
        clf.fit(Xn, ty)
        vp = clf.predict_proba(Vn)
        vll = float(-np.log(np.maximum(vp[np.arange(len(vy)), vy], 1e-12)).mean())
        if best_l1 is None or vll < best_l1[0]:
            best_l1 = (vll, C, clf, vp)
    _, c1, clf1, vp1 = best_l1
    up1 = clf1.predict_proba(Un)
    nf1 = int(np.sum(np.any(np.abs(clf1.coef_) > 1e-4, axis=0)))
    np1 = int(np.sum(np.abs(clf1.coef_) > 1e-4)) + 3
    vll1, ull1, thr1, vst1, ust1 = evaluate_model_on_splits(vp1, up1, vy, uy, vts, uts, vlr, vsr, ulr, usr, sym, cooldown)
    cands.append(dict(name=f"SparseL1_Lin(C={c1})", kind="linear", nf=nf1, npar=np1, vll=vll1, ull=ull1, thr=thr1, vst=vst1, ust=ust1,
                      weights=[round(float(v), 6) for v in clf1.coef_.ravel()], bias=[round(float(v), 6) for v in clf1.intercept_]))

    # 2) Ridge L2 Linear (38 pure 7-TF features, 117 params)
    best_l2 = None
    for C in [0.0005, 0.003, 0.02, 0.1]:
        clf = LogisticRegression(C=C, solver="lbfgs", max_iter=300, random_state=42)
        clf.fit(Xn, ty)
        vp = clf.predict_proba(Vn)
        vll = float(-np.log(np.maximum(vp[np.arange(len(vy)), vy], 1e-12)).mean())
        if best_l2 is None or vll < best_l2[0]:
            best_l2 = (vll, C, clf, vp)
    _, c2, clf2, vp2 = best_l2
    up2 = clf2.predict_proba(Un)
    vll2, ull2, thr2, vst2, ust2 = evaluate_model_on_splits(vp2, up2, vy, uy, vts, uts, vlr, vsr, ulr, usr, sym, cooldown)
    cands.append(dict(name=f"RidgeL2_Lin(C={c2})", kind="linear", nf=mtf.F, npar=3 * mtf.F + 3, vll=vll2, ull=ull2, thr=thr2, vst=vst2, ust=ust2,
                      weights=[round(float(v), 6) for v in clf2.coef_.ravel()], bias=[round(float(v), 6) for v in clf2.intercept_]))

    # 3) Tiny Bottleneck MLP (38 -> 16 -> 3)
    vp3, up3, np3 = mtf.fit_mlp(Xn, ty, Vn, vy, Un, uy, h1=16, h2=None, wd=0.12, dropout=0.25, epochs=30)
    vll3, ull3, thr3, vst3, ust3 = evaluate_model_on_splits(vp3, up3, vy, uy, vts, uts, vlr, vsr, ulr, usr, sym, cooldown)
    cands.append(dict(name="TinyBottleneck_MLP16", kind="mlp1", nf=mtf.F, npar=np3, vll=vll3, ull=ull3, thr=thr3, vst=vst3, ust=ust3))

    # 4) Deep MLP (38 -> 128 -> 64 -> 3)
    vp4, up4, np4 = mtf.fit_mlp(Xn, ty, Vn, vy, Un, uy, h1=128, h2=64, wd=0.08, dropout=0.30, epochs=30)
    vll4, ull4, thr4, vst4, ust4 = evaluate_model_on_splits(vp4, up4, vy, uy, vts, uts, vlr, vsr, ulr, usr, sym, cooldown)
    cands.append(dict(name="Deep_128x64_MLP", kind="mlp2", nf=mtf.F, npar=np4, vll=vll4, ull=ull4, thr=thr4, vst=vst4, ust=ust4))

    print(f"  {'Model':<23} {'Feats':>5} {'Params':>6} | {'Val dLL':>8} {'Uns dLL':>8} | {'Calls':>5} {'WR%':>6} {'NetR':>8} {'PF':>5} {'MaxDD':>6} | {'Mo+':>5} {'Wk+':>6} {'Day+':>7}")
    for c in cands:
        u = c["ust"]
        print(
            f"  {c['name']:<23} {c['nf']:>5} {c['npar']:>6} | {vbase-c['vll']:>+8.5f} {ubase-c['ull']:>+8.5f} | "
            f"{u['calls']:>5} {u['wr']*100:>5.1f}% {u['net_r']:>+8.1f} {u['pf']:>5.2f} {u['max_dd']:>6.1f} | "
            f"{u['months_pos'][0]:>2}/{u['months_pos'][1]:<2} {u['weeks_pos'][0]:>2}/{u['weeks_pos'][1]:<3} {u['days_pos'][0]:>3}/{u['days_pos'][1]:<3}"
        )

    # Top 6 timeframes/features discovered by Sparse L1 for THIS specific market
    W = clf1.coef_
    imp = np.max(np.abs(W), axis=0)
    top_idx = [i for i in np.argsort(imp)[::-1][:6] if imp[i] > 1e-4]
    top_str = ", ".join(f"{mtf.FEATURE_NAMES[i]}({(W[0,i]-W[1,i]):+.3f})" for i in top_idx)
    print(f"  Top {sym} signals (Buy-Sell slope): {top_str}")

    # Discover top explicit shallow rule (depth 2..3) for THIS market on VAL (2025) -> test ONCE on UNSEEN (2026)
    vsym = np.full(len(vy), sym, dtype=object)
    usym = np.full(len(uy), sym, dtype=object)
    best_rule = None
    for side_name, tr_r, pred_code in [("LONG", tlr, 0), ("SHORT", tsr, 1)]:
        y_bin = (tr_r > 0.0).astype(np.int32)
        for depth in (2, 3):
            tree = DecisionTreeClassifier(max_depth=depth, min_samples_leaf=max(300, len(tx) // 60), class_weight="balanced", random_state=42)
            tree.fit(tx, y_bin)
            rules = mtf.extract_tree_rules(tree, mtf.FEATURE_NAMES)
            vl = tree.apply(vx); ul = tree.apply(ux)
            for lid, cond, _ in rules:
                vst = mtf.sim_signals(np.full(len(vy), pred_code), vl == lid, vts, vsym, vlr, vsr, cooldown)
                if vst["calls"] >= 25 and vst["pf"] >= 1.12:
                    ust = mtf.sim_signals(np.full(len(uy), pred_code), ul == lid, uts, usym, ulr, usr, cooldown)
                    score = vst["pf"] * math.log1p(vst["calls"])
                    if best_rule is None or score > best_rule[0]:
                        best_rule = (score, side_name, depth, cond, vst, ust)
    if best_rule is not None:
        _, sname, dp, cond, vst, ust = best_rule
        print(f"  Discovered {sym} Rule [{sname}, d={dp}]: IF {cond}")
        print(f"    VAL 2025:   {vst['calls']:>4}t WR={vst['wr']*100:.1f}% {vst['net_r']:>+6.1f}R PF={vst['pf']:.2f} MaxDD={vst['max_dd']:.1f}R Mo+={vst['months_pos'][0]}/{vst['months_pos'][1]}")
        print(f"    UNSEEN 2026:{ust['calls']:>4}t WR={ust['wr']*100:.1f}% {ust['net_r']:>+6.1f}R PF={ust['pf']:.2f} MaxDD={ust['max_dd']:.1f}R Mo+={ust['months_pos'][0]}/{ust['months_pos'][1]} Wk+={ust['weeks_pos'][0]}/{ust['weeks_pos'][1]} Day+={ust['days_pos'][0]}/{ust['days_pos'][1]}")
    else:
        print(f"  Discovered {sym} Rule: none cleared strict VAL 2025 PF>=1.12 bar")

    # Select best honest model by VAL logloss (preferring linear when tied within 0.0005)
    best_c = min(cands, key=lambda c: c["vll"] + (0.0 if c["kind"] == "linear" else 0.0004))
    best_lin = min([c for c in cands if c["kind"] == "linear"], key=lambda c: c["vll"])
    if out_dir is not None:
        out_dir.mkdir(parents=True, exist_ok=True)
        # Always export the best low-capacity linear model per market
        payload = export_per_market_json(sym, best_lin, mean, std, decision_tf, horizon, sl_mult, tp_mult, len(tx), len(vx), len(ux), ubase)
        if wf_from is not None:
            kind = "l1" if best_lin["name"].startswith("SparseL1") else "l2"
            folds = walk_forward(kind, X, Y, lr_, sr_, ts, sym, cooldown, wf_from)
            if folds:
                payload["walk_forward"] = {"folds": folds}
        ok, why = gate(payload["unseen_calls"], payload["unseen_pf"], payload["unseen_net_r"],
                       payload["unseen_months_pos"], payload.get("walk_forward", {}).get("folds"))
        payload["gate_pass"] = ok
        payload["gate_reason"] = why
        print(f"  GATE {sym}: {'PASS' if ok else 'FAIL'} - {why}")
        (out_dir / f"{sym}.json").write_text(json.dumps(payload, indent=2), encoding="utf-8")

    return dict(sym=sym, best=best_c, best_lin=best_lin, deep=cands[-1], rule=best_rule, vbase=vbase, ubase=ubase)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cache-dir", type=Path, required=True)
    ap.add_argument("--out-dir", type=Path, default=None)
    ap.add_argument("--decision-tf", type=int, default=15)
    ap.add_argument("--horizon", type=int, default=16)
    ap.add_argument("--sl-mult", type=float, default=1.5)
    ap.add_argument("--tp-mult", type=float, default=2.25)
    ap.add_argument("--symbols", nargs="*", default=None)
    ap.add_argument("--walk-forward-from", type=int, default=None,
                    help="first test year of the rolling yearly walk-forward (e.g. 2021); written into each model JSON")
    args = ap.parse_args()

    order = args.symbols or ["XAUUSD", "NAS100", "SPX500", "GER40", "UK100", "EURUSD", "GBPUSD", "USDJPY", "USDCAD", "AUDUSD", "EURJPY", "GBPJPY"]
    summaries = []
    for sym in order:
        fp = args.cache_dir / f"{sym}.f64"
        if not fp.exists():
            print(f"MISSING cache: {fp}")
            continue
        s = run_single_market(fp, args.decision_tf, args.horizon, args.sl_mult, args.tp_mult, args.out_dir,
                              args.walk_forward_from)
        if s:
            summaries.append(s)

    print("\n================ FINAL PER-MARKET SUMMARY (STRICTLY UNSEEN 2026) ================")
    print(f"{'Market':<8} | {'Best Low-Cap Linear':<21} {'Uns NetR':>8} {'PF':>5} {'Mo+':>5} {'Wk+':>6} | {'Deep 128x64 MLP':<15} {'Uns NetR':>8} {'PF':>5} | {'Discovered Rule PF (NetR)':>25}")
    print("-" * 118)
    for s in summaries:
        bl = s["best_lin"]; dp = s["deep"]; rl = s["rule"]
        u1 = bl["ust"]; u2 = dp["ust"]
        r_txt = f"{rl[1]} PF={rl[5]['pf']:.2f} ({rl[5]['net_r']:+.1f}R)" if rl else "-"
        print(
            f"{s['sym']:<8} | {bl['name']:<21} {u1['net_r']:>+8.1f} {u1['pf']:>5.2f} {u1['months_pos'][0]:>2}/{u1['months_pos'][1]:<2} {u1['weeks_pos'][0]:>2}/{u1['weeks_pos'][1]:<3} | "
            f"{'DeepMLP':<15} {u2['net_r']:>+8.1f} {u2['pf']:>5.2f} | {r_txt:>25}"
        )


if __name__ == "__main__":
    main()
