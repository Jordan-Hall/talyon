#!/usr/bin/env python3
"""Yearly walk-forward of the global swing model recipe on free tick data.

The shipped swing.json passed one chronological 30% holdout of 1-hour CSVs that
only start in 2024, and its training stopped early on that same holdout. This
re-runs the exact recipe (tools/train_gpu.py: 24 features, 1.5 ATR stop, 2.0 ATR
target, 16-bar horizon, 24->128->64->3 MLP) year by year on 1-hour bars rebuilt
from the 1-minute tick cache (2019-2026, real spread, UTC times as the hub
serves them):

  for each test year Y: train on everything before Y-1, early-stop on Y-1,
  then trade Y once with the shipped call gate (p >= 0.45, gap >= 0.08).

The verdict uses the same evidence gate as the app.

  python tools/walk_forward_swing.py --cache-dir build/kaggle/data/m1 --first-year 2021
"""

from __future__ import annotations

import argparse
import contextlib
import datetime as dt
import io
import json
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import train_gpu as tg  # noqa: E402
import train_per_market_mtf as tpm  # noqa: E402

HORIZON, SL_ATR, TP_ATR, STEP = 16, 1.5, 2.0, 12
MIN_P, MIN_GAP = 0.45, 0.08


def hourly_bars(f64: Path):
    """(time, open, high, low, close, ticks, mean spread) per UTC hour, time = hour start."""
    m = np.fromfile(f64, dtype=np.float64).reshape(-1, 11)
    ts = m[:, 0].astype(np.int64)
    b = ts // 3600
    s = np.flatnonzero(np.r_[True, b[1:] != b[:-1]])
    e = np.r_[s[1:] - 1, len(ts) - 1]
    ticks = np.add.reduceat(m[:, 5], s)
    sp = np.add.reduceat(m[:, 9] * m[:, 5], s) / np.maximum(ticks, 1.0)
    return list(zip((b[s] * 3600).tolist(), m[s, 1].tolist(), np.maximum.reduceat(m[:, 2], s).tolist(),
                    np.minimum.reduceat(m[:, 3], s).tolist(), m[e, 4].tolist(), np.maximum(ticks, 1.0).tolist(),
                    sp.tolist()))


def series(f64: Path):
    bars = hourly_bars(f64)
    X, Y, lr_, sr_, _ = tg.compute_features_and_triple_barrier(bars, HORIZON, SL_ATR, TP_ATR)
    idx = tg.compute_features_and_triple_barrier.last_idx
    ts = np.array([bars[i][0] for i in idx], dtype=np.int64)
    return X, Y, lr_, sr_, ts


def trade(P, lr_, sr_):
    """The shipped call gate and cooldown, one series at a time."""
    part = np.sort(P, axis=1)
    pred = P.argmax(axis=1)
    called = (part[:, -1] >= MIN_P) & ((part[:, -1] - part[:, -2]) >= MIN_GAP) & (pred != 2)
    out, i = [], 0
    while i < len(P):
        if called[i]:
            out.append(float(lr_[i] if pred[i] == 0 else sr_[i]))
            i += STEP
        else:
            i += 1
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cache-dir", type=Path, required=True)
    ap.add_argument("--first-year", type=int, default=2021)
    ap.add_argument("--out", type=Path, default=Path("build/walk_forward_swing.json"))
    ap.add_argument("--attach", type=Path, nargs="*", default=[],
                    help="swing.json model files to stamp with these folds; the hub's gate then needs most years profitable")
    args = ap.parse_args()

    data = {}
    for f in sorted(args.cache_dir.glob("*.f64")):
        data[f.stem] = series(f)
        print(f"{f.stem}: {len(data[f.stem][0]):,} hourly samples", flush=True)
    last = max(dt.datetime.fromtimestamp(int(d[4][-1]), tz=dt.timezone.utc).year for d in data.values())

    folds = []
    for year in range(args.first_year, last + 1):
        v0, t0, t1 = tpm.year_ts(year - 1), tpm.year_ts(year), tpm.year_ts(year + 1)
        pick = lambda m: [np.concatenate([d[k][m(d[4])] for d in data.values()]) for k in range(4)]  # noqa: E731
        tx, ty, _, _ = pick(lambda t: t < v0)
        vx, vy, vlr, vsr = pick(lambda t: (t >= v0) & (t < t0))
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                model = tg.train_deep_mlp(tx, ty, vx, vy, vlr, vsr, "swing", epochs=80, wd=0.04, dropout=0.25,
                                          step_bars=STEP)
        except RuntimeError as e:
            print(f"  {year}: model did not beat base rates on {year - 1} ({e}); no trades", flush=True)
            folds.append(dict(label=str(year), calls=0, net_r=0.0, pf=0.0, gross_win=0.0, gross_loss=0.0))
            continue
        mean, std = np.array(model["mean"]), np.array(model["std"])
        W = [np.array(model[k], dtype=np.float64) for k in ("w1", "b1", "w2", "b2", "w3", "b3")]
        W[0] = W[0].reshape(tg.H1, tg.F)
        W[2] = W[2].reshape(tg.H2, tg.H1)
        W[4] = W[4].reshape(tg.C, tg.H2)
        rs, per = [], {}
        for sym, (X, _, lr_, sr_, ts) in data.items():
            m = (ts >= t0) & (ts < t1)
            if m.sum() < 200:
                continue
            r = trade(tg.predict_2layer(*W, (X[m] - mean) / std), lr_[m], sr_[m])
            rs += r
            per[sym] = round(sum(r), 1)
        r = np.array(rs)
        gw, gl = float(r[r > 0].sum()), float(-r[r <= 0].sum())
        fold = dict(label=str(year), calls=len(r), net_r=round(float(r.sum()), 2),
                    pf=round(gw / gl, 3) if gl > 0 else 0.0, gross_win=round(gw, 3), gross_loss=round(gl, 3),
                    by_market=per)
        folds.append(fold)
        print(f"  {year}: {fold['calls']:>5}t {fold['net_r']:>+8.1f}R PF {fold['pf']:.2f}  {per}", flush=True)

    ok, why = tpm.gate(0, 0.0, 0.0, (0, 0), folds)
    print(f"\nGATE global swing (walk-forward {args.first_year}-{last}): {'PASS' if ok else 'FAIL'} - {why}")
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(dict(pass_=ok, reason=why, folds=folds), indent=1))
    attach(args.attach, folds)


def attach(paths, folds):
    """Write the folds into model files as `walk_forward`, the field the Rust evidence gate reads."""
    keep = ("label", "calls", "net_r", "pf", "gross_win", "gross_loss")
    for p in paths:
        model = json.loads(p.read_text())
        model["walk_forward"] = {"folds": [{k: f[k] for k in keep} for f in folds]}
        p.write_text(json.dumps(model))
        print(f"attached {len(folds)} walk-forward folds to {p}")


if __name__ == "__main__":
    main()
