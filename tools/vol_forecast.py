#!/usr/bin/env python3
"""Pre-registered: a small model that corrects the app's volatility estimate.

The app sizes a volatility-targeted entry from `entry_guards::realised_vol`:
the plain deviation of the last 100 closes. It does not know the time of day
and forgets nothing until it drops off the end. The model reads the same
candles and predicts one number, ln(next 12 candles' volatility / that
estimate), so its answer has no units and one model serves every market.

Inputs, all from the candle window the engine already has (WINDOW candles):
  v_i = half the squared return plus half the squared range / (4 ln 2)
  ln(rms v over the last 1, 4, 16 and 48 candles / estimate)
  ln(rms v of the next 12 candles' clock slots on earlier days in the window
     / estimate), 0 with no such candle
Ridge, one set of weights per timeframe, all markets pooled. The answer is
held to 1/2 .. 3 times the estimate.

Fit 2019-2022. Unseen: 2023, 2024, 2025, 2026, one by one, never refit.
Score: QLIKE (the standard volatility loss; a too-low guess, which makes a
position too big, costs most), and how far the 12-candle move in units of the
guess strays from its usual size.
Gate for a timeframe: lower QLIKE than the estimate in >= 80% of markets and,
pooled, in every unseen year. BTC is not in the data and is not claimed.
Even in a timeframe that passes, a market the model did not improve keeps the
app's own estimate: only the improved ones are written out (first run: gold on
M5 and M15 and GBPJPY on H1 got worse, so they are left alone).

  python tools/vol_forecast.py [--emit crates/talyon-core/src/rules/vol_model.json]
"""
from __future__ import annotations

import argparse
import json
from multiprocessing import Pool
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parent.parent
MARKETS = ("XAUUSD", "EURUSD", "GBPUSD", "AUDUSD", "USDJPY", "USDCAD", "EURJPY", "GBPJPY", "NAS100", "SPX500", "GER40")
TFS = {"M5": 5, "M15": 15, "M30": 30, "H1": 60, "H4": 240}
WINDOW, EST, AHEAD, LAGS = 300, 100, 12, (1, 4, 16, 48)
LO, HI = np.log(0.5), np.log(3.0)
FIT_TO = 1672531200    # 2023-01-01
YEARS = (2023, 2024, 2025, 2026)


def bars(sym, minutes):
    m = np.fromfile(ROOT / f"build/kaggle/data/m1/{sym}.f64", dtype=np.float64).reshape(-1, 11)[:, :5]
    b = m[:, 0].astype(np.int64) // (minutes * 60)
    s = np.flatnonzero(np.r_[True, b[1:] != b[:-1]])
    e = np.r_[s[1:] - 1, len(m) - 1]
    return b[s] * minutes * 60, np.maximum.reduceat(m[:, 2], s), np.minimum.reduceat(m[:, 3], s), m[e, 4]


def rows(job):
    """Features and answers at every 12th candle of one market and timeframe."""
    sym, tf = job
    return (sym, tf) + window_rows(tf, *bars(sym, TFS[tf]))


def window_rows(tf, t, h, l, c):
    r = np.r_[0.0, np.diff(np.log(c))]
    v = .5 * r * r + .5 * np.log(h / l) ** 2 / (4 * np.log(2))
    v[0] = 0
    at = np.arange(WINDOW - 1, len(c) - AHEAD, AHEAD)
    # As realised_vol: the deviation (about the mean) of the last 99 returns of 100 closes.
    est = np.std(np.lib.stride_tricks.sliding_window_view(r, EST - 1)[at - EST + 2], axis=1, ddof=1)
    cum = np.r_[0.0, np.cumsum(v)]
    x = [np.log(np.sqrt((cum[at + 1] - cum[at + 1 - n]) / n) + 1e-12) for n in LAGS]
    # Same clock slots on earlier days of the window.
    step = TFS[tf] * 60
    slot_sum, slot_n = np.zeros(len(at)), np.zeros(len(at))
    for d in range(1, WINDOW * step // 86400 + 8):
        for k in range(1, AHEAD + 1):
            want = t[at] + k * step - d * 86400
            j = np.searchsorted(t, want)
            j = np.minimum(j, len(t) - 1)
            ok = (t[j] == want) & (j > at - WINDOW + 1) & (j <= at)
            slot_sum += np.where(ok, v[j], 0); slot_n += ok
    good = est > 0
    lest = np.log(np.maximum(est, 1e-12))
    slot = np.where(slot_n > 0, np.log(np.sqrt(slot_sum / np.maximum(slot_n, 1)) + 1e-12) - lest, 0.0)
    X = np.stack([a - lest for a in x] + [slot], 1)
    crr = np.r_[0.0, np.cumsum(r * r)]
    fut = np.sqrt((crr[at + 1 + AHEAD] - crr[at + 1]) / AHEAD)
    good &= (fut > 0) & np.isfinite(X).all(1)
    X = np.clip(X, -3, 3)
    y = np.log(np.maximum(fut, 1e-12)) - lest
    move = np.abs(np.log(c[at + AHEAD] / c[at])) / np.sqrt(AHEAD) / np.maximum(est, 1e-12)
    return t[at][good], X[good], y[good], move[good]


def sample_case(weights):
    """A made-up M30 series and the model's answer: the Rust code must give the same."""
    g = np.random.default_rng(7)
    n = WINDOW + AHEAD
    t = 1_700_000_000 // 1800 * 1800 + 1800 * np.arange(n + 96)
    t = np.r_[t[:150], t[246:]]                       # a weekend-like hole
    c = 100 * np.exp(np.cumsum(g.normal(0, .001, n) * (1 + np.sin(np.arange(n) / 7.6))))
    h, l = c * (1 + g.uniform(0, .001, n)), c * (1 - g.uniform(0, .001, n))
    x = window_rows("M30", t, h, l, c)[1]
    assert len(x) == 1
    ratio = float(np.exp(np.clip(np.r_[x[0], 1] @ np.array(weights), LO, HI)))
    return {"bars": [[int(a), *(float(q) for q in b)] for a, *b in zip(t[:WINDOW], h, l, c)], "ratio": ratio}


def qlike(y, f):
    d = 2 * (y - f)
    return float(np.mean(np.exp(d) - d - 1))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--emit")
    a = ap.parse_args()
    with Pool(3) as p:
        data = p.map(rows, [(s, tf) for tf in TFS for s in MARKETS], chunksize=2)
    out = {}
    for tf in TFS:
        d = [x for x in data if x[1] == tf]
        X = np.concatenate([x[3][x[2] < FIT_TO - AHEAD * TFS[tf] * 60] for x in d])
        Y = np.concatenate([x[4][x[2] < FIT_TO - AHEAD * TFS[tf] * 60] for x in d])
        Z = np.c_[X, np.ones(len(X))]
        w = np.linalg.solve(Z.T @ Z + np.diag([10.0] * X.shape[1] + [0]), Z.T @ Y)
        w[-1] += .5 * np.log(np.mean(np.exp(2 * (Y - Z @ w))))      # mean variance, not mean log
        guess = lambda x: np.clip(np.c_[x, np.ones(len(x))] @ w, LO, HI)
        cells, by_year = {}, {}
        for s, _, t, x, y, mv in d:
            u = t >= FIT_TO
            f = guess(x[u])
            cells[s] = (qlike(y[u], 0 * f), qlike(y[u], f))
        yr = lambda t: t.astype("datetime64[s]").astype("datetime64[Y]").astype(int) + 1970
        for k in YEARS:
            y = np.concatenate([x[4][yr(x[2]) == k] for x in d]); f = np.concatenate([guess(x[3][yr(x[2]) == k]) for x in d])
            by_year[k] = (qlike(y, 0 * y), qlike(y, f))
        y = np.concatenate([x[4][x[2] >= FIT_TO] for x in d]); f = np.concatenate([guess(x[3][x[2] >= FIT_TO]) for x in d])
        mv = np.concatenate([x[5][x[2] >= FIT_TO] for x in d])
        won = sum(n < o for o, n in cells.values())
        ok = won >= .8 * len(cells) and all(n < o for o, n in by_year.values())
        big = lambda z: round(float(np.mean(z > 3 * np.sqrt(np.mean(z ** 2)))) * 100, 2)
        spread = lambda z: round(float(np.std(z) / np.mean(z)), 3)
        r2 = 1 - np.var(y - f) / np.var(y)
        out[tf] = {"gate": "PASS" if ok else "FAIL", "weights": [round(float(q), 5) for q in w], "fit_rows": len(X), "unseen_rows": len(y),
                   "r2_of_correction": round(float(r2), 3), "markets_better": f"{won}/{len(cells)}",
                   "qlike_by_year": {k: [round(o, 3), round(n, 3)] for k, (o, n) in by_year.items()},
                   "qlike_by_market": {k: [round(o, 3), round(n, 3)] for k, (o, n) in cells.items()},
                   "move_spread": [spread(mv), spread(mv / np.exp(f))], "moves_over_3x_pct": [big(mv), big(mv / np.exp(f))],
                   "guess_quantiles": [round(float(q), 2) for q in np.exp(np.quantile(f, [.01, .1, .5, .9, .99]))]}
        print(tf, json.dumps(out[tf], indent=None))
    if a.emit:
        keep = {k: {"weights": v["weights"], "markets": [m for m, (o, n) in v["qlike_by_market"].items() if n < o]}
                for k, v in out.items() if v["gate"] == "PASS"}
        Path(a.emit).write_text("{\n" + ",\n".join(f' "{k}": {json.dumps(v)}' for k, v in keep.items()) + "\n}\n")
        Path(a.emit).with_name("vol_model_check.json").write_text(json.dumps(sample_case(keep["M30"]["weights"])) + "\n")
    (ROOT / "build/vol_forecast.json").write_text(json.dumps(out, indent=1))


if __name__ == "__main__":
    main()
