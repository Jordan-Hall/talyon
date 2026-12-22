#!/usr/bin/env python3
"""Do the per-market models lose to trading costs, or is there no edge to pay them with?

Repeats the shipped walk-forward (fit on the years before Y-1, choose on Y-1,
trade Y once) on slower decisions, and scores the same trades twice: as they
would have paid the spread, and with no cost at all. Overnight swap is not
counted, which flatters the slower rows.

    python tools/market_edge_check.py --cache-dir build/kaggle/data/m1 --workers 2
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import os
from concurrent.futures import ProcessPoolExecutor, as_completed
from pathlib import Path

for k in ("OMP_NUM_THREADS", "OPENBLAS_NUM_THREADS", "MKL_NUM_THREADS"):
    os.environ.setdefault(k, "1")

import numpy as np  # noqa: E402

import discover_mtf_spot_strategies as mtf  # noqa: E402
import train_per_market_mtf as tm  # noqa: E402

# decision minutes, bars held at most, stop and target in units of the bar's range
SETUPS = {"15m": (15, 16, 1.5, 2.25), "1h": (60, 24, 1.5, 2.25), "4h": (240, 30, 1.5, 2.25)}


def cost_of(lr: np.ndarray, sr: np.ndarray) -> np.ndarray:
    """The spread each row paid, in R. A side that was stopped lost exactly 1R
    plus the spread; with neither stopped, the two sides sum to minus twice it
    (the target is further than the stop, so a target on one side stops the other)."""
    worst = np.minimum(lr, sr)
    return np.where(worst <= -1.0, -worst - 1.0, -(lr + sr) / 2.0)


def one(path: str, name: str) -> dict | None:
    tf, hold, sl, tp = SETUPS[name]
    built = mtf.build_symbol_dataset(Path(path), tf, hold, sl, tp)
    if built is None:
        return None
    X, Y, lr, sr, ts = built
    cost = cost_of(lr, sr)
    sym = Path(path).stem
    cooldown = max(6, hold // 2)
    gap = tf * 60 * hold  # a row's outcome is known only after this long
    folds, free = [], []
    for year in range(2021, dt.datetime.fromtimestamp(int(ts[-1]), tz=dt.timezone.utc).year + 1):
        v0, t0, t1 = tm.year_ts(year - 1), tm.year_ts(year), tm.year_ts(year + 1)
        tr, va, te = ts < v0 - gap, (ts >= v0) & (ts < t0 - gap), (ts >= t0) & (ts < t1)
        if tr.sum() < 1000 or va.sum() < 300 or te.sum() < 300:
            continue
        mean, std = X[tr].mean(0), np.maximum(X[tr].std(0), 1e-3)
        clf, vp = tm.fit_linear("l2", (X[tr] - mean) / std, Y[tr], (X[va] - mean) / std, Y[va])
        up = clf.predict_proba((X[te] - mean) / std)
        _, _, thr, _, st = tm.evaluate_model_on_splits(
            vp, up, Y[va], Y[te], ts[va], ts[te], lr[va], sr[va], lr[te], sr[te], sym, cooldown)
        part, pred = np.sort(up, 1), up.argmax(1)
        call = (part[:, -1] >= thr[0]) & (part[:, -1] - part[:, -2] >= thr[1]) & (pred != 2)
        g = mtf.sim_signals(pred, call, ts[te], np.full(te.sum(), sym, dtype=object),
                            lr[te] + cost[te], sr[te] + cost[te], cooldown)
        assert g["calls"] == st["calls"]
        folds.append({k: st[k] for k in ("calls", "net_r", "gross_win", "gross_loss")})
        free.append(g["net_r"])
    if not folds:
        return None
    ok, why = tm.gate(0, 0, 0, [], folds)
    n = sum(f["calls"] for f in folds)
    net, gross = sum(f["net_r"] for f in folds), sum(free)
    return dict(market=sym, setup=name, trades=int(n), years=len(folds), net=round(net, 1),
                gross=round(gross, 1), net_each=round(net / max(n, 1), 4), gross_each=round(gross / max(n, 1), 4),
                years_up=sum(f["net_r"] > 0 for f in folds), ok=bool(ok), why=why)


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--cache-dir", type=Path, required=True)
    ap.add_argument("--symbols", nargs="*")
    ap.add_argument("--setups", nargs="*", default=list(SETUPS))
    ap.add_argument("--workers", type=int, default=2)
    ap.add_argument("--out", type=Path)
    a = ap.parse_args()
    files = [p for p in sorted(a.cache_dir.glob("*.f64")) if not a.symbols or p.stem in a.symbols]
    rows = []
    with ProcessPoolExecutor(a.workers, max_tasks_per_child=1) as pool:
        for f in as_completed([pool.submit(one, str(p), s) for p in files for s in a.setups]):
            if r := f.result():
                rows.append(r)
                print(f"{r['setup']:>3} {r['market']:<7} {r['trades']:>6} trades  before costs {r['gross_each']:+.3f}R  "
                      f"after {r['net_each']:+.3f}R  years up {r['years_up']}/{r['years']}  {'PASS' if r['ok'] else 'fail'}", flush=True)
    for s in a.setups:
        x = [r for r in rows if r["setup"] == s]
        n = max(sum(r["trades"] for r in x), 1)
        print(f"ALL {s}: {n} trades, before costs {sum(r['gross'] for r in x) / n:+.4f}R, "
              f"after {sum(r['net'] for r in x) / n:+.4f}R, {sum(r['ok'] for r in x)}/{len(x)} pass")
    if a.out:
        a.out.write_text(json.dumps(rows, indent=1))


if __name__ == "__main__":
    main()
