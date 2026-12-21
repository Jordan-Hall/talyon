#!/usr/bin/env python3
"""Does knowing market structure make better models? A pre-registered test on free data.

Every arm below uses the same free data (Dukascopy-style tick archive -> 1-minute
.f64 cache), the same triple-barrier labels, the same yearly walk-forward
(fit before Y-1, pick thresholds on Y-1, trade Y once) and the same evidence
gate the app uses. The arms are fixed here, before any result is seen:

  A    the shipped 38 raw multi-timeframe features            (L1 logistic)
  B    A without the 5 tick/spread features (OHLC only)        (L1 logistic)
  C    B + causal market-structure features                    (L1 logistic)
  S    structure features alone                                (L1 logistic)
  C-gb B + structure, gradient-boosted trees (can learn interactions)

Structure features, for 15m, 1h and 4h, built only from confirmed swings
(a fractal pivot of K bars is known K bars after it, never earlier):
  trend (HH+HL / LH+LL), distance to last swing high / low, position inside the
  last leg, break of structure, change of character, liquidity sweep, fair-value
  gap; plus distance to the previous day's high and low.

It also asks whether the raw model "already knows" structure: a probe trained
on arm A's features tries to recover the 1h trend state on unseen years.

  python tools/structure_experiment.py --cache-dir build/kaggle/data/m1 --walk-forward-from 2021
  python tools/structure_experiment.py --selftest      # causality (truncation-invariance) test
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
from sklearn.ensemble import HistGradientBoostingClassifier
from sklearn.linear_model import LogisticRegression

warnings.filterwarnings("ignore")
sys.path.insert(0, str(Path(__file__).resolve().parent))
import discover_mtf_spot_strategies as mtf  # noqa: E402
import train_per_market_mtf as tpm  # noqa: E402

PIVOT_K = 3
DECAY = 8.0
TF_NAMES = ["m15", "h1", "h4"]
PER_TF = ["trend", "d_sh", "d_sl", "leg_pos", "bos", "choch", "sweep", "fvg"]
STRUCT_NAMES = [f"{tf}_{f}" for tf in TF_NAMES for f in PER_TF] + ["d_pdh", "d_pdl"]
TICK_COLS = [0, 1, 2, 3, 4]


def bars_from_m1(f64_path: Path, tf_min: int):
    """Decision bars exactly as mtf.build_symbol_dataset makes them (ts = closing minute)."""
    m1 = np.fromfile(f64_path, dtype=np.float64).reshape(-1, 11)
    ts1 = m1[:, 0].astype(np.int64)
    bucket = ts1 // (tf_min * 60)
    new_b = np.empty(len(ts1), dtype=bool)
    new_b[0] = True
    new_b[1:] = bucket[1:] != bucket[:-1]
    starts = np.flatnonzero(new_b)
    ends = np.append(starts[1:] - 1, len(ts1) - 1)
    return (ts1[ends], m1[starts, 1], np.maximum.reduceat(m1[:, 2], starts),
            np.minimum.reduceat(m1[:, 3], starts), m1[ends, 4])


def aggregate(ts, o, h, l, c, tf_sec):
    """Completed higher-timeframe bars plus, for each base bar, its bucket index."""
    b = ts // tf_sec
    new_b = np.empty(len(ts), dtype=bool)
    new_b[0] = True
    new_b[1:] = b[1:] != b[:-1]
    s = np.flatnonzero(new_b)
    e = np.append(s[1:] - 1, len(ts) - 1)
    return (o[s], np.maximum.reduceat(h, s), np.minimum.reduceat(l, s), c[e]), np.cumsum(new_b) - 1


def structure_on(h, l, c):
    """Per-bar structure state after bar i closes, using only bars <= i."""
    n = len(c)
    sc = mtf.rolling_median_approx(np.maximum(h - l, 1e-9), 20)
    out = np.zeros((n, len(PER_TF)), dtype=np.float64)
    k = PIVOT_K
    last_sh = prev_sh = last_sl = prev_sl = math.nan
    sh_broken = sl_broken = True
    age = {"bos_u": 1e9, "bos_d": 1e9, "ch_u": 1e9, "ch_d": 1e9,
           "sw_u": 1e9, "sw_d": 1e9, "fv_u": 1e9, "fv_d": 1e9}
    trend = 0
    for i in range(n):
        for key in age:
            age[key] += 1
        # Swings confirmed by this close: pivot at j = i - k needs bars j-k .. j+k = i.
        j = i - k
        if j - k >= 0:
            if h[j] >= h[j - k:i + 1].max():
                prev_sh, last_sh, sh_broken = last_sh, h[j], False
            if l[j] <= l[j - k:i + 1].min():
                prev_sl, last_sl, sl_broken = last_sl, l[j], False
        # Break of structure / change of character against the prior trend.
        if not sh_broken and c[i] > last_sh:
            sh_broken = True
            age["ch_u" if trend < 0 else "bos_u"] = 0
        if not sl_broken and c[i] < last_sl:
            sl_broken = True
            age["ch_d" if trend > 0 else "bos_d"] = 0
        # Liquidity sweep: wick through the swing, close back inside.
        if not math.isnan(last_sh) and h[i] > last_sh and c[i] < last_sh:
            age["sw_d"] = 0
        if not math.isnan(last_sl) and l[i] < last_sl and c[i] > last_sl:
            age["sw_u"] = 0
        if i >= 2:
            if l[i] > h[i - 2]:
                age["fv_u"] = 0
            if h[i] < l[i - 2]:
                age["fv_d"] = 0
        if not (math.isnan(prev_sh) or math.isnan(prev_sl)):
            hh, hl = last_sh > prev_sh, last_sl > prev_sl
            trend = 1 if (hh and hl) else (-1 if (not hh and not hl) else 0)
        d = lambda a: math.exp(-a / DECAY)  # noqa: E731
        s = sc[i]
        out[i, 0] = trend
        out[i, 1] = 0.0 if math.isnan(last_sh) else np.clip((last_sh - c[i]) / s, -8, 8)
        out[i, 2] = 0.0 if math.isnan(last_sl) else np.clip((c[i] - last_sl) / s, -8, 8)
        if not (math.isnan(last_sh) or math.isnan(last_sl)) and last_sh > last_sl:
            out[i, 3] = np.clip((c[i] - last_sl) / (last_sh - last_sl) - 0.5, -1.5, 1.5)
        out[i, 4] = d(age["bos_u"]) - d(age["bos_d"])
        out[i, 5] = d(age["ch_u"]) - d(age["ch_d"])
        out[i, 6] = d(age["sw_u"]) - d(age["sw_d"])
        out[i, 7] = d(age["fv_u"]) - d(age["fv_d"])
    return out


def structure_features(ts, o, h, l, c):
    """All structure columns at every decision bar; HTF values from the last completed bucket."""
    cols = [structure_on(h, l, c)]
    for tf_sec in (3600, 14400):
        (_, hh, ll, cc), bid = aggregate(ts, o, h, l, c, tf_sec)
        st = structure_on(hh, ll, cc)
        prev = bid - 1
        cols.append(np.where((prev >= 0)[:, None], st[np.maximum(prev, 0)], 0.0))
    (_, dh, dl, _), did = aggregate(ts, o, h, l, c, 86400)
    sc = mtf.rolling_median_approx(np.maximum(h - l, 1e-9), 20)
    p = np.maximum(did - 1, 0)
    has = (did >= 1)
    d_pdh = np.where(has, np.clip((dh[p] - c) / sc, -16, 16), 0.0)
    d_pdl = np.where(has, np.clip((c - dl[p]) / sc, -16, 16), 0.0)
    cols.append(np.column_stack([d_pdh, d_pdl]))
    return np.hstack(cols).astype(np.float32)


def selftest():
    """Features at bar t must not change when every bar after t is removed."""
    rng = np.random.default_rng(7)
    n = 3000
    ts = 1_700_000_000 + 900 * np.arange(n, dtype=np.int64)
    c = 100 + np.cumsum(rng.normal(0, 0.2, n))
    o = np.append(c[0], c[:-1])
    h = np.maximum(o, c) + rng.random(n) * 0.15
    l = np.minimum(o, c) - rng.random(n) * 0.15
    full = structure_features(ts, o, h, l, c)
    for t in rng.integers(200, n - 1, 40):
        part = structure_features(ts[:t + 1], o[:t + 1], h[:t + 1], l[:t + 1], c[:t + 1])
        if not np.allclose(part[t], full[t], atol=1e-5):
            bad = [STRUCT_NAMES[i] for i in np.flatnonzero(~np.isclose(part[t], full[t], atol=1e-5))]
            raise SystemExit(f"LEAK at bar {t}: {bad}")
    print(f"selftest ok: {len(STRUCT_NAMES)} structure features are causal at 40 random cut points")


def fit_gb(Xn, ty, Vn, vy):
    best = None
    for lr, leaves in [(0.05, 15), (0.05, 31)]:
        clf = HistGradientBoostingClassifier(learning_rate=lr, max_leaf_nodes=leaves, max_iter=200,
                                             min_samples_leaf=200, l2_regularization=1.0,
                                             early_stopping=False, random_state=42)
        clf.fit(Xn, ty)
        vp = clf.predict_proba(Vn)
        vll = float(-np.log(np.maximum(vp[np.arange(len(vy)), vy], 1e-12)).mean())
        if best is None or vll < best[0]:
            best = (vll, clf, vp)
    return best[1], best[2]


def walk_forward(kind, X, Y, lr_, sr_, ts, sym, cooldown, first_year):
    """tpm.walk_forward with a choice of learner; same folds, thresholds and simulator."""
    if kind == "l1":
        return tpm.walk_forward("l1", X, Y, lr_, sr_, ts, sym, cooldown, first_year)
    last_year = dt.datetime.fromtimestamp(int(ts[-1]), tz=dt.timezone.utc).year
    folds = []
    for year in range(first_year, last_year + 1):
        v0, t0, t1 = tpm.year_ts(year - 1), tpm.year_ts(year), tpm.year_ts(year + 1)
        m_tr, m_va, m_te = ts < v0, (ts >= v0) & (ts < t0), (ts >= t0) & (ts < t1)
        if m_tr.sum() < 1500 or m_va.sum() < 500 or m_te.sum() < 300:
            continue
        clf, vp = fit_gb(X[m_tr], Y[m_tr], X[m_va], Y[m_va])
        up = clf.predict_proba(X[m_te])
        _, _, thr, _, ust = tpm.evaluate_model_on_splits(
            vp, up, Y[m_va], Y[m_te], ts[m_va], ts[m_te], lr_[m_va], sr_[m_va], lr_[m_te], sr_[m_te], sym, cooldown)
        folds.append(dict(label=str(year), calls=int(ust["calls"]), net_r=round(float(ust["net_r"]), 2),
                          pf=round(float(ust["pf"]), 3), gross_win=round(float(ust["gross_win"]), 3),
                          gross_loss=round(float(ust["gross_loss"]), 3)))
        print(f"    walk-forward {year}: {ust['calls']:>4}t {ust['net_r']:>+7.1f}R PF={ust['pf']:.2f}")
    return folds


def probe(Xa, target, ts, split_year=2025):
    """Can arm A's features recover the 1h trend state on unseen years? Balanced accuracy."""
    tr, te = ts < tpm.year_ts(split_year), ts >= tpm.year_ts(split_year)
    y = (target + 1).astype(int)
    if len(np.unique(y[tr])) < 3 or te.sum() < 500:
        return None
    mean, std = Xa[tr].mean(0), np.maximum(Xa[tr].std(0), 1e-3)
    out = {}
    for name, clf in [("linear", LogisticRegression(C=0.1, max_iter=300)),
                      ("trees", HistGradientBoostingClassifier(max_iter=150, random_state=42))]:
        clf.fit((Xa[tr] - mean) / std, y[tr])
        pred = clf.predict((Xa[te] - mean) / std)
        out[name] = float(np.mean([(pred[y[te] == k] == k).mean() for k in range(3) if (y[te] == k).any()]))
    return out


ARMS = ["A", "B", "C", "S", "C-gb"]


def run_market(fp: Path, args):
    sym = fp.stem
    res = mtf.build_symbol_dataset(fp, args.decision_tf, args.horizon, args.sl_mult, args.tp_mult)
    if res is None:
        print(f"SKIP {sym}: insufficient bars")
        return None
    X, Y, lr_, sr_, ts = res
    bts, bo, bh, bl, bc = bars_from_m1(fp, args.decision_tf)
    S_all = structure_features(bts, bo, bh, bl, bc)
    pos = np.searchsorted(bts, ts)
    assert np.all(bts[pos] == ts), "decision-bar timestamps did not line up"
    S = S_all[pos]
    B = np.delete(X, TICK_COLS, axis=1)
    sets = {"A": X, "B": B, "C": np.hstack([B, S]), "S": S, "C-gb": np.hstack([B, S])}
    cooldown = max(6, args.horizon // 2)
    print(f"\n==================== {sym}: {len(ts):,} samples ====================")
    out = {"symbol": sym, "arms": {}}
    for arm in ARMS:
        print(f"  arm {arm} ({sets[arm].shape[1]} features)")
        folds = walk_forward("gb" if arm.endswith("-gb") else "l1", sets[arm], Y, lr_, sr_, ts, sym,
                             cooldown, args.walk_forward_from)
        ok, why = tpm.gate(0, 0.0, 0.0, (0, 0), folds)
        net = sum(f["net_r"] for f in folds)
        gw, gl = sum(f["gross_win"] for f in folds), sum(f["gross_loss"] for f in folds)
        out["arms"][arm] = dict(pass_=ok, reason=why, calls=sum(f["calls"] for f in folds), net_r=round(net, 1),
                                pf=round(gw / gl, 3) if gl > 0 else 0.0,
                                years_up=f"{sum(f['net_r'] > 0 for f in folds)}/{len(folds)}", folds=folds)
        print(f"  GATE {sym} {arm}: {'PASS' if ok else 'FAIL'} - {why}")
    pr = probe(X, S[:, STRUCT_NAMES.index("h1_trend")], ts)
    out["probe_h1_trend"] = pr
    if pr:
        print(f"  probe: raw features recover 1h trend with balanced accuracy "
              f"linear {pr['linear']:.3f}, trees {pr['trees']:.3f} (chance 0.333)")
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cache-dir", type=Path)
    ap.add_argument("--out", type=Path, default=Path("build/structure_experiment.json"))
    ap.add_argument("--decision-tf", type=int, default=15)
    ap.add_argument("--horizon", type=int, default=16)
    ap.add_argument("--sl-mult", type=float, default=1.5)
    ap.add_argument("--tp-mult", type=float, default=2.25)
    ap.add_argument("--walk-forward-from", type=int, default=2021)
    ap.add_argument("--symbols", nargs="*", default=None)
    ap.add_argument("--selftest", action="store_true")
    args = ap.parse_args()
    selftest()
    if args.selftest:
        return
    if not args.cache_dir:
        raise SystemExit("--cache-dir is required")
    files = sorted(args.cache_dir.glob("*.f64"))
    if args.symbols:
        files = [f for f in files if f.stem in set(args.symbols)]
    results = []
    for fp in files:
        r = run_market(fp, args)
        if r:
            results.append(r)
            args.out.parent.mkdir(parents=True, exist_ok=True)
            args.out.write_text(json.dumps(results, indent=1))

    print("\n================ STRUCTURE EXPERIMENT: walk-forward, unseen years only ================")
    print(f"{'Market':<8} " + " ".join(f"{a:>22}" for a in ARMS) + "   probe(lin/trees)")
    for r in results:
        cells = []
        for a in ARMS:
            v = r["arms"][a]
            cells.append(f"{'P' if v['pass_'] else '-'} {v['net_r']:+7.1f}R PF{v['pf']:.2f} {v['years_up']:>4}")
        p = r["probe_h1_trend"]
        ptxt = f"{p['linear']:.2f}/{p['trees']:.2f}" if p else "-"
        print(f"{r['symbol']:<8} " + " ".join(f"{c:>22}" for c in cells) + f"   {ptxt}")
    for a in ARMS:
        n_pass = sum(r["arms"][a]["pass_"] for r in results)
        tot = sum(r["arms"][a]["net_r"] for r in results)
        print(f"arm {a:<5}: {n_pass}/{len(results)} markets pass, total {tot:+.1f}R")


if __name__ == "__main__":
    main()
