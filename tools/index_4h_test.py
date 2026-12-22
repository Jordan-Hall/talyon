#!/usr/bin/env python3
"""Does the 4-hour index recipe from market_edge_check.py hold on years it was never tried on?

GER40 passed there on 2025 and 2026 alone, one of 33 combinations tried. This
repeats the same recipe, nothing re-tuned, on the earlier years in the tick
archive, and charges what that check left out: a gap through the stop fills at
the open, and every night held pays financing (2.5% a year broker markup, plus
the year's benchmark rate when long, less it when short; rates approximate).

    talyon-ticks export-m1 --store ~/tick-archive --symbol GER40 --from 2009-01-01 --out build/long-m1/GER40.f64
    python tools/index_4h_test.py --cache-dir build/long-m1

Decided before the first run: only GER40 decides, only on years before 2021,
by the shipped evidence gate on the harsher result. The others are context.
"""

from __future__ import annotations

import argparse
import datetime as dt
import os
from pathlib import Path

for k in ("OMP_NUM_THREADS", "OPENBLAS_NUM_THREADS", "MKL_NUM_THREADS"):
    os.environ.setdefault(k, "2")

import numpy as np  # noqa: E402

import discover_mtf_spot_strategies as mtf  # noqa: E402
import train_per_market_mtf as tm  # noqa: E402
from market_edge_check import SETUPS  # noqa: E402

TF, HOLD, SL, TP = SETUPS["4h"]
COOLDOWN = max(6, HOLD // 2)
MARKUP = 0.025
EUR = {2011: .9, 2012: .2, 2013: .1, 2014: .1, 2015: -.1, 2016: -.3, 2022: 0., 2023: 3.2, 2024: 3.6, 2025: 2.2, 2026: 2.}
USD = {2016: .4, 2017: 1., 2018: 1.8, 2019: 2.2, 2020: .4, 2022: 1.7, 2023: 5., 2024: 5.1, 2025: 4.2, 2026: 3.7}


def rate(sym: str, year: int) -> float:
    return (EUR.get(year, -.4) if sym == "GER40" else USD.get(year, .1)) / 100


def bars(m1: np.ndarray):
    """The decision bars exactly as build_symbol_dataset makes them."""
    b = m1[:, 0].astype(np.int64) // (TF * 60)
    s = np.flatnonzero(np.r_[True, b[1:] != b[:-1]])
    e = np.r_[s[1:] - 1, len(b) - 1]
    n = np.maximum(np.add.reduceat(m1[:, 5], s), 1.0)
    return (m1[e, 0].astype(np.int64), m1[s, 1], np.maximum.reduceat(m1[:, 2], s), np.minimum.reduceat(m1[:, 3], s),
            m1[e, 4], np.add.reduceat(m1[:, 9] * m1[:, 5], s) / n)


def trade(B, scale, i: int, side: int, sym: str) -> float:
    """One trade from the close of bar i, in R, with gaps, spread and nights."""
    ts, o, h, l, c, sp = B
    risk, goal, at = SL * scale[i], TP * scale[i], c[i]
    for j in range(i + 1, i + HOLD + 1):
        worst, best = ((l[j], h[j]) if side > 0 else (h[j], l[j]))
        if (o[j] - at) * side <= -risk:
            r = (o[j] - at) * side / risk
            break
        if (worst - at) * side <= -risk:
            r = -1.0
            break
        if (best - at) * side >= goal:
            r = goal / risk
            break
    else:
        r = (c[j] - at) * side / risk
    nights = (ts[j] - 75_600) // 86_400 - (ts[i] - 75_600) // 86_400
    y = dt.datetime.fromtimestamp(int(ts[i]), tz=dt.timezone.utc).year
    return float(r - sp[i] / risk - nights * at / risk * (MARKUP + side * rate(sym, y)) / 365)


def picks(side: np.ndarray, call: np.ndarray):
    """Rows traded: a call, then nothing for COOLDOWN rows (as sim_signals)."""
    i = 0
    while i < len(side):
        if call[i]:
            yield i
            i += COOLDOWN
        else:
            i += 1


def run(path: Path) -> None:
    sym = path.stem
    built = mtf.build_symbol_dataset(path, TF, HOLD, SL, TP)
    if built is None:
        raise SystemExit(f"{sym}: too few bars")
    X, Y, lr, sr, ts = built
    m1 = np.fromfile(path).reshape(-1, 11)
    B = bars(m1)
    del m1
    scale = mtf.rolling_median_approx(np.maximum(B[2] - B[3], 1e-9), 20)
    at = np.searchsorted(B[0], ts)
    assert (B[0][at] == ts).all()
    print(f"\n{sym}: {len(ts):,} decisions, {dt.datetime.fromtimestamp(int(ts[0]), tz=dt.timezone.utc):%Y-%m-%d} on")
    folds, gap = [], TF * 60 * HOLD
    for year in range(2011, 2027):
        v0, t0, t1 = tm.year_ts(year - 1), tm.year_ts(year), tm.year_ts(year + 1)
        tr, va, te = ts < v0 - gap, (ts >= v0) & (ts < t0 - gap), (ts >= t0) & (ts < t1)
        if tr.sum() < 1000 or va.sum() < 300 or te.sum() < 300:
            continue
        mean, std = X[tr].mean(0), np.maximum(X[tr].std(0), 1e-3)
        clf, vp = tm.fit_linear("l2", (X[tr] - mean) / std, Y[tr], (X[va] - mean) / std, Y[va])
        up = clf.predict_proba((X[te] - mean) / std)
        _, _, thr, _, old = tm.evaluate_model_on_splits(
            vp, up, Y[va], Y[te], ts[va], ts[te], lr[va], sr[va], lr[te], sr[te], sym, COOLDOWN)
        part, pred = np.sort(up, 1), up.argmax(1)
        call = (part[:, -1] >= thr[0]) & (part[:, -1] - part[:, -2] >= thr[1]) & (pred != 2)
        rows = at[te]
        took = list(picks(pred, call))
        assert len(took) == old["calls"]
        r = np.array([trade(B, scale, rows[i], 1 if pred[i] == 0 else -1, sym) for i in took])
        # What simply buying at the same pace made that year.
        buy = np.array([trade(B, scale, rows[i], 1, sym) for i in range(0, len(rows), COOLDOWN)])
        longs = int(sum(pred[i] == 0 for i in took))
        folds.append(dict(year=year, calls=len(r), net_r=float(r.sum()), gross_win=float(r[r > 0].sum()),
                          gross_loss=float(-r[r <= 0].sum()), r=r, buy=buy))
        print(f"  {year}: {len(r):>4} trades ({longs} buys)  without fees/gaps {old['net_r']:+6.1f}R  "
              f"with {r.sum():+6.1f}R  just buying {buy.mean() if len(buy) else 0:+.3f}R each")
    for name, keep in (("NEVER TRIED (before 2021)", [f for f in folds if f["year"] < 2021]),
                       ("already seen (2021 on)", [f for f in folds if f["year"] >= 2021])):
        if not keep:
            continue
        ok, why = tm.gate(0, 0, 0, [], keep)
        r = np.concatenate([f["r"] for f in keep])
        b = np.concatenate([f["buy"] for f in keep])
        se = r.std(ddof=1) / len(r) ** .5 if len(r) > 1 else float("nan")
        print(f"  {name}: {len(r)} trades, {r.mean():+.3f}R each (give or take {2 * se:.3f}), just buying {b.mean():+.3f}R, "
              f"{'PASS' if ok else 'FAIL'}: {why}")


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--cache-dir", type=Path, required=True)
    ap.add_argument("--symbols", nargs="*", default=["GER40", "NAS100", "SPX500"])
    a = ap.parse_args()
    for s in a.symbols:
        run(a.cache_dir / f"{s}.f64")
