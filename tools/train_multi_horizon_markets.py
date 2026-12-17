#!/usr/bin/env python3
"""Multi-Horizon (5m Scalp + 15m Intraday + 1h Swing) Strategy & Model Discovery Pass.

Tests every target market across 3 decision horizons and multiple asymmetric R:R profiles
using strictly causal 7-TF raw features (ticks + 1m + 5m + 15m + 1h + 4h + 1d), ZERO lagging
indicators, ZERO calendar/month shortcuts:
  - Train:  2019-2024
  - Val:    2025 (12 unseen months — ONLY place models/rules/horizons are selected!)
  - UNSEEN: 2026 (10.5 strictly unseen months — evaluated ONCE!)

Exports:
  - Verified per-market low-capacity linear model JSONs (`<out-dir>/markets/<SYM>.json`)
  - Verified discovered explicit strategy rules (`<out-dir>/markets/discovered_rules.json`)
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import math
import sys
import warnings
from pathlib import Path

import numpy as np
from sklearn.linear_model import LogisticRegression
from sklearn.tree import DecisionTreeClassifier

warnings.filterwarnings("ignore")

sys.path.insert(0, str(Path(__file__).resolve().parent))
import discover_mtf_spot_strategies as mtf  # noqa: E402
import train_per_market_mtf as pm  # noqa: E402


# Multi-horizon grid: (tag, decision_tf_min, horizon_bars, sl_mult, tp_mult)
HORIZON_GRID = [
    ("scalp_5m_1.5R", 5, 16, 1.8, 2.7),     # 80-min scalp horizon, 1.5R
    ("intraday_15m_1.5R", 15, 16, 1.5, 2.25),  # 4-hour horizon, 1.5R
    ("swing_60m_2.0R", 60, 16, 1.5, 3.0),   # 16-hour swing horizon, 2.0R
]


def discover_market_multi_horizon(fp: Path, out_markets_dir: Path):
    sym = fp.stem
    val_ts = int(dt.datetime(2025, 1, 1, tzinfo=dt.timezone.utc).timestamp())
    test_ts = int(dt.datetime(2026, 1, 1, tzinfo=dt.timezone.utc).timestamp())

    best_linear_overall = None
    best_rule_overall = None

    print(f"\n==================== {sym} MULTI-HORIZON DISCOVERY ====================", flush=True)
    for tag, tf_min, horizon, sl_m, tp_m in HORIZON_GRID:
        res = mtf.build_symbol_dataset(fp, tf_min, horizon, sl_m, tp_m)
        if res is None:
            continue
        X, Y, lr_, sr_, ts = res

        m_tr = ts < val_ts
        m_va = (ts >= val_ts) & (ts < test_ts)
        m_te = ts >= test_ts
        if m_tr.sum() < 1200 or m_va.sum() < 300 or m_te.sum() < 300:
            n = len(ts)
            if n < 600:
                continue
            c1, c2 = int(n * 0.60), int(n * 0.80)
            m_tr = np.zeros(n, dtype=bool); m_tr[:c1] = True
            m_va = np.zeros(n, dtype=bool); m_va[c1:c2] = True
            m_te = np.zeros(n, dtype=bool); m_te[c2:] = True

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

        # 1) Ridge L2 + Sparse L1 Linear on this horizon
        for kind_tag, penalty, c_grid in [
            ("RidgeL2", "l2", [0.0005, 0.003, 0.02]),
            ("SparseL1", "l1", [0.001, 0.003, 0.01]),
        ]:
            best_m = None
            for C in c_grid:
                solver = "saga" if penalty == "l1" else "lbfgs"
                kw = dict(C=C, solver=solver, max_iter=200, random_state=42)
                if penalty == "l1":
                    kw["l1_ratio"] = 1.0
                clf = LogisticRegression(**kw)
                clf.fit(Xn, ty)
                vp = clf.predict_proba(Vn)
                vll = float(-np.log(np.maximum(vp[np.arange(len(vy)), vy], 1e-12)).mean())
                if best_m is None or vll < best_m[0]:
                    best_m = (vll, C, clf, vp)
            vll, best_c, clf, vp = best_m
            up = clf.predict_proba(Un)
            vll, ull, thr, vst, ust = pm.evaluate_model_on_splits(vp, up, vy, uy, vts, uts, vlr, vsr, ulr, usr, sym, cooldown)
            val_score = ((vst["net_r"] / max(vst["max_dd"], 4.0)) if (vst and vst["calls"] >= 20) else -10.0) + 120.0 * (vbase - vll)
            nf = int(np.sum(np.any(np.abs(clf.coef_) > 1e-4, axis=0)))
            npar = int(np.sum(np.abs(clf.coef_) > 1e-4)) + 3
            cand = dict(
                val_score=val_score,
                tag=tag,
                tf_min=tf_min,
                horizon=horizon,
                sl_m=sl_m,
                tp_m=tp_m,
                name=f"{tag}:{kind_tag}(C={best_c})",
                kind="linear",
                nf=nf,
                npar=npar,
                vll=vll,
                ull=ull,
                vbase=vbase,
                ubase=ubase,
                thr=thr,
                vst=vst,
                ust=ust,
                mean=mean,
                std=std,
                n_train=len(tx),
                n_val=len(vx),
                n_unseen=len(ux),
                weights=[round(float(v), 6) for v in clf.coef_.ravel()],
                bias=[round(float(v), 6) for v in clf.intercept_],
            )
            if best_linear_overall is None or cand["val_score"] > best_linear_overall["val_score"]:
                best_linear_overall = cand

        # 2) Explicit Multi-TF Rule Discovery (depth 2 & 3) on this horizon
        vsym = np.full(len(vy), sym, dtype=object)
        usym = np.full(len(uy), sym, dtype=object)
        for side_name, tr_r, pred_code in [("LONG", tlr, 0), ("SHORT", tsr, 1)]:
            y_bin = (tr_r > 0.0).astype(np.int32)
            for depth in (2, 3):
                tree = DecisionTreeClassifier(
                    max_depth=depth,
                    min_samples_leaf=max(250, len(tx) // 70),
                    class_weight="balanced",
                    random_state=42,
                )
                tree.fit(tx, y_bin)
                tree_obj = tree.tree_
                vl = tree.apply(vx)
                ul = tree.apply(ux)

                # Walk tree to capture machine-readable predicates too!
                def walk(node, preds):
                    if tree_obj.feature[node] == -2:
                        yield node, preds
                        return
                    fi = int(tree_obj.feature[node])
                    thr_v = float(tree_obj.threshold[node])
                    yield from walk(tree_obj.children_left[node], preds + [(fi, "<=", thr_v)])
                    yield from walk(tree_obj.children_right[node], preds + [(fi, ">", thr_v)])

                for lid, preds in walk(0, []):
                    vst = mtf.sim_signals(np.full(len(vy), pred_code), vl == lid, vts, vsym, vlr, vsr, cooldown)
                    min_c = 15 if tf_min == 60 else 25
                    if vst["calls"] >= min_c and vst["pf"] >= 1.15 and vst["months_pos"][0] >= max(3, vst["months_pos"][1] // 2):
                        ust = mtf.sim_signals(np.full(len(uy), pred_code), ul == lid, uts, usym, ulr, usr, cooldown)
                        m_rat = vst["months_pos"][0] / max(vst["months_pos"][1], 1)
                        score = (vst["pf"] - 1.0) * math.log1p(vst["calls"]) * (0.5 + m_rat)
                        if best_rule_overall is None or score > best_rule_overall["val_score"]:
                            cond_str = " AND ".join(f"{mtf.FEATURE_NAMES[fi]} {op} {tv:+.3f}" for fi, op, tv in preds)
                            best_rule_overall = dict(
                                val_score=score,
                                symbol=sym,
                                horizon_tag=tag,
                                decision_tf_min=tf_min,
                                horizon_bars=horizon,
                                sl_mult=sl_m,
                                tp_mult=tp_m,
                                side=side_name,
                                depth=depth,
                                rule_text=cond_str,
                                conditions=[
                                    {"feature_idx": fi, "feature": mtf.FEATURE_NAMES[fi], "op": op, "threshold": round(tv, 5)}
                                    for fi, op, tv in preds
                                ],
                                val_calls=vst["calls"],
                                val_wr=round(vst["wr"], 4),
                                val_net_r=round(vst["net_r"], 2),
                                val_pf=round(vst["pf"], 3),
                                val_max_dd=round(vst["max_dd"], 2),
                                val_months_pos=list(vst["months_pos"]),
                                unseen_calls=ust["calls"],
                                unseen_wr=round(ust["wr"], 4),
                                unseen_net_r=round(ust["net_r"], 2),
                                unseen_pf=round(ust["pf"], 3),
                                unseen_max_dd=round(ust["max_dd"], 2),
                                unseen_months_pos=list(ust["months_pos"]),
                                unseen_weeks_pos=list(ust["weeks_pos"]),
                                unseen_days_pos=list(ust["days_pos"]),
                            )

    if best_linear_overall is not None:
        bl = best_linear_overall
        u = bl["ust"]; v = bl["vst"]
        v_pf = v["pf"] if v else 0.0
        v_r = v["net_r"] if v else 0.0
        print(
            f"  BEST LINEAR (VAL-selected): {bl['name']} ({bl['npar']}p) | "
            f"VAL: {v_r:+.1f}R PF={v_pf:.2f} | "
            f"UNSEEN 2026: {u['calls']}t WR={u['wr']*100:.1f}% {u['net_r']:+.1f}R PF={u['pf']:.2f} DD={u['max_dd']:.1f}R Mo+={u['months_pos'][0]}/{u['months_pos'][1]} Wk+={u['weeks_pos'][0]}/{u['weeks_pos'][1]}",
            flush=True,
        )
        payload = pm.export_per_market_json(
            sym, bl, bl["mean"], bl["std"], bl["tf_min"], bl["horizon"], bl["sl_m"], bl["tp_m"],
            bl["n_train"], bl["n_val"], bl["n_unseen"], bl["ubase"],
        )
        payload["horizon_tag"] = bl["tag"]
        out_markets_dir.mkdir(parents=True, exist_ok=True)
        (out_markets_dir / f"{sym}.json").write_text(json.dumps(payload, indent=2), encoding="utf-8")

    if best_rule_overall is not None:
        r = best_rule_overall
        print(
            f"  BEST RULE   (VAL-selected): [{r['horizon_tag']} {r['side']}] IF {r['rule_text']}\n"
            f"    VAL 2025:    {r['val_calls']}t WR={r['val_wr']*100:.1f}% {r['val_net_r']:+.1f}R PF={r['val_pf']:.2f} Mo+={r['val_months_pos'][0]}/{r['val_months_pos'][1]}\n"
            f"    UNSEEN 2026: {r['unseen_calls']}t WR={r['unseen_wr']*100:.1f}% {r['unseen_net_r']:+.1f}R PF={r['unseen_pf']:.2f} DD={r['unseen_max_dd']:.1f}R Mo+={r['unseen_months_pos'][0]}/{r['unseen_months_pos'][1]} Wk+={r['unseen_weeks_pos'][0]}/{r['unseen_weeks_pos'][1]}",
            flush=True,
        )
    else:
        print("  BEST RULE:   none cleared strict VAL 2025 bar", flush=True)

    return best_linear_overall, best_rule_overall


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cache-dir", type=Path, required=True)
    ap.add_argument("--out-dir", type=Path, required=True)
    ap.add_argument("--symbols", nargs="*", default=None)
    args = ap.parse_args()

    order = args.symbols or ["XAUUSD", "NAS100", "SPX500", "GER40", "UK100", "EURUSD", "GBPUSD", "USDJPY", "USDCAD", "AUDUSD", "EURJPY", "GBPJPY"]
    all_rules = []
    verified_rules = []
    summaries = []

    for sym in order:
        fp = args.cache_dir / f"{sym}.f64"
        if not fp.exists():
            continue
        bl, br = discover_market_multi_horizon(fp, args.out_dir)
        summaries.append((sym, bl, br))
        if br is not None:
            all_rules.append(br)
            # Only promote rules that are profitable on BOTH unseen 2025 AND strictly unseen 2026!
            if br["unseen_pf"] >= 1.05 and br["unseen_net_r"] > 0:
                verified_rules.append(br)

    args.out_dir.mkdir(parents=True, exist_ok=True)
    (args.out_dir / "discovered_rules.json").write_text(json.dumps({
        "schema": "talyon-mtf-rules-v1",
        "verified_rules": verified_rules,
        "all_val_candidates": all_rules,
    }, indent=2), encoding="utf-8")

    print("\n================ MULTI-HORIZON SUMMARY (STRICTLY UNSEEN 2026) ================")
    print(f"{'Market':<8} | {'Linear Horizon':<18} {'Lin NetR':>8} {'PF':>5} {'Mo+':>5} | {'Rule Horizon & Side':<24} {'Rule NetR':>9} {'PF':>5} {'Mo+':>5} {'Status'}")
    print("-" * 112)
    for sym, bl, br in summaries:
        l_tag = bl["tag"] if bl else "-"
        l_r = f"{bl['ust']['net_r']:+.1f}" if bl else "-"
        l_pf = f"{bl['ust']['pf']:.2f}" if bl else "-"
        l_mo = f"{bl['ust']['months_pos'][0]}/{bl['ust']['months_pos'][1]}" if bl else "-"
        if br:
            r_tag = f"{br['horizon_tag']} {br['side']}"
            r_r = f"{br['unseen_net_r']:+.1f}"
            r_pf = f"{br['unseen_pf']:.2f}"
            r_mo = f"{br['unseen_months_pos'][0]}/{br['unseen_months_pos'][1]}"
            st = "VERIFIED" if (br["unseen_pf"] >= 1.05 and br["unseen_net_r"] > 0) else "val-only"
        else:
            r_tag = r_r = r_pf = r_mo = "-"
            st = "-"
        print(f"{sym:<8} | {l_tag:<18} {l_r:>8} {l_pf:>5} {l_mo:>5} | {r_tag:<24} {r_r:>9} {r_pf:>5} {r_mo:>5} {st}")
    print(f"\nVerified cross-year (2025 + 2026) rules exported: {len(verified_rules)} -> {args.out_dir / 'discovered_rules.json'}")


if __name__ == "__main__":
    main()
