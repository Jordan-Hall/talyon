#!/usr/bin/env python3
"""Pre-registered: daily trend following over many markets, sized by a learned
volatility forecast. Free data only.

Why this one: tools/tick_experiment.py and tools/structure_experiment.py found
no tradable direction inside the day, but found volatility predictable. Slow
trend over many markets is the remaining rule with outside evidence behind it.
Everything below was fixed before a result was seen; no parameter is tuned here.

Signals, read at the daily close, filled at the next day's open:
  TREND   mean sign of the 21, 63 and 252 day price change, in -1..1
  TRENDL  TREND, long side only
  DONCH   20-day breakout in, 10-day breakout out, both sides
  LONG    always long: the control. A signal that only matches it has found a
          rising market, not an edge.
Size: 10% a year of volatility per market (at most 3x), by a volatility from
  EWMA    lambda 0.94 of squared daily returns
  MODEL   ridge on log volatility over 1, 5, 22 and 66 days, the day's range,
          and the same for the average market; pooled, refit each year on
          earlier years only, target the next 5 days' volatility
Costs: spread on every change of position; overnight financing every calendar
  day: a markup on both sides (CFD style), and the US policy rate paid by
  longs and earned by shorts on indices and gold. FX interest differentials
  are left out (not in the data): FX results are price plus markup only.

Gate (all must hold, on days from 2012 on; FX and BTC from their first year):
  portfolio net > 0; >= 50 trades; trade PF >= 1.10; >= 2/3 of years up;
  net > 0 in both halves; net > 0 with one more day of delay and with double
  costs; and a higher Sharpe than LONG sized the same way.

  python tools/trend_vol_experiment.py [--out build/trend_vol_experiment.json]
  python tools/trend_vol_experiment.py --selftest    # no signal sees the future
"""
from __future__ import annotations

import argparse
import datetime as dt
import json
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parent.parent
D1 = {"XAUUSD": "xauusd", "NAS100": "nas100", "SP500": "sp500", "GER40": "ger40", "BTCUSD": "btcusd"}
M1 = ["EURUSD", "GBPUSD", "AUDUSD", "USDJPY", "USDCAD", "EURJPY", "GBPJPY"]
# (cost per unit of position changed, yearly financing markup, pays the policy rate)
COST = {"XAUUSD": (1.0e-4, 0.025, True), "NAS100": (1.0e-4, 0.025, True), "SP500": (1.0e-4, 0.025, True),
        "GER40": (1.0e-4, 0.025, True), "BTCUSD": (5.0e-4, 0.15, False)}
FX_COST = (0.7e-4, 0.01, False)
# Average US policy rate by year, per cent.
RATE = {2005: 3.2, 2006: 5.0, 2007: 5.0, 2008: 1.9, 2009: .2, 2010: .2, 2011: .1, 2012: .1, 2013: .1, 2014: .1, 2015: .1,
        2016: .4, 2017: 1.0, 2018: 1.8, 2019: 2.2, 2020: .4, 2021: .1, 2022: 1.7, 2023: 5.0, 2024: 5.1, 2025: 4.2, 2026: 3.7}
TEST_FROM = 2012
TARGET = 0.10
CAP = 3.0
WARMUP = 260
SIGNALS = ("TREND", "TRENDL", "DONCH", "LONG")


def load():
    out = {}
    for sym, f in D1.items():
        a = np.genfromtxt(ROOT / f"data/bars/{f}_d1_broker_time.csv", delimiter=",", skip_header=1, usecols=range(5))
        out[sym] = a
    for sym in M1:
        m = np.fromfile(ROOT / f"build/kaggle/data/m1/{sym}.f64", dtype=np.float64).reshape(-1, 11)[:, :5]
        # The trading day ends at 22:00 UTC; Sunday evening belongs to Monday.
        day = (m[:, 0] + 2 * 3600) // 86400
        s = np.flatnonzero(np.r_[True, day[1:] != day[:-1]])
        e = np.r_[s[1:] - 1, len(m) - 1]
        out[sym] = np.c_[day[s] * 86400, m[s, 1], np.maximum.reduceat(m[:, 2], s), np.minimum.reduceat(m[:, 3], s), m[e, 4]]
    for sym, a in out.items():
        a = a[np.all(np.isfinite(a), 1) & (a[:, 4] > 0)]
        assert np.all(np.diff(a[:, 0]) > 0), sym
        wd = np.array([dt.datetime.fromtimestamp(t, dt.timezone.utc).weekday() for t in a[:, 0]])
        out[sym] = a if sym == "BTCUSD" else a[wd < 5]
    return out


def roll(x, n, f):
    r = np.full(len(x), np.nan)
    if len(x) >= n:
        r[n - 1:] = f(np.lib.stride_tricks.sliding_window_view(x, n), axis=1)
    return r


def signal(name, a):
    c, h, l = a[:, 4], a[:, 2], a[:, 3]
    n = len(c)
    if name == "LONG":
        return np.ones(n)
    if name in ("TREND", "TRENDL"):
        s = np.zeros(n)
        for k in (21, 63, 252):
            s[k:] += np.sign(c[k:] - c[:-k]) / 3
        return np.maximum(s, 0) if name == "TRENDL" else s
    hi, lo = np.r_[np.nan, roll(h, 20, np.max)[:-1]], np.r_[np.nan, roll(l, 20, np.min)[:-1]]
    xh, xl = np.r_[np.nan, roll(h, 10, np.max)[:-1]], np.r_[np.nan, roll(l, 10, np.min)[:-1]]
    s, p = np.zeros(n), 0
    for i in range(n):
        if (p > 0 and c[i] < xl[i]) or (p < 0 and c[i] > xh[i]):
            p = 0
        if c[i] > hi[i]:
            p = 1
        elif c[i] < lo[i]:
            p = -1
        s[i] = p
    return s


def returns(a):
    return np.r_[0.0, np.diff(np.log(a[:, 4]))]


def per_year(sym):
    return 365 if sym == "BTCUSD" else 260


def ewma(r):
    v = np.empty(len(r))
    acc = np.mean(r[1:23] ** 2) if len(r) > 23 else np.mean(r ** 2)
    for i, x in enumerate(r):
        acc = .94 * acc + .06 * x * x
        v[i] = acc
    return np.sqrt(v)


def vol_features(a):
    r2 = returns(a) ** 2
    rng = np.log(a[:, 2] / a[:, 3]) ** 2 / (4 * np.log(2))
    v = .5 * (r2 + rng)
    f = [np.log(np.sqrt(roll(v, n, np.mean)) + 1e-4) for n in (1, 5, 22, 66)]
    f.append(np.log(np.sqrt(roll(r2, 22, np.mean)) + 1e-4))
    return np.stack(f, 1)


def vol_model(data):
    """Each market's forecast of daily volatility over the next 5 days, walk-forward."""
    feats, target, base = {}, {}, {}
    by_day = {}
    for s, a in data.items():
        feats[s] = vol_features(a)
        r2 = returns(a) ** 2
        fut = np.full(len(a), np.nan)
        fut[:-5] = np.log(np.sqrt(np.lib.stride_tricks.sliding_window_view(r2, 5).mean(1)[1:]) + 1e-4)
        target[s] = fut
        base[s] = np.log(ewma(returns(a)) + 1e-4)
        for d, x, m in zip(a[:, 0] // 86400, feats[s][:, 1], feats[s][:, 3]):
            if np.isfinite(x) and np.isfinite(m):
                by_day.setdefault(d, []).append(x - m)
    x = {s: np.c_[feats[s], [np.mean(by_day.get(d, [0.0])) for d in data[s][:, 0] // 86400]] for s in data}
    years = {s: years_of(a) for s, a in data.items()}
    pred = {s: np.full(len(a), np.nan) for s, a in data.items()}
    for y in range(2007, 2027):
        X, Y = [], []
        for s in data:
            ok = (years[s] < y) & np.isfinite(x[s]).all(1) & np.isfinite(target[s])
            ok[np.flatnonzero(years[s] < y)[-5:]] = False  # their 5-day answer reaches into the test year
            X.append(x[s][ok]); Y.append(target[s][ok])
        X, Y = np.concatenate(X), np.concatenate(Y)
        if len(X) < 500:
            continue
        mu, sd = X.mean(0), X.std(0)
        Z = np.c_[(X - mu) / sd, np.ones(len(X))]
        w = np.linalg.solve(Z.T @ Z + np.diag([10.0] * X.shape[1] + [0]), Z.T @ Y)
        bias = np.log(np.sqrt(np.mean(np.exp(2 * (Y - Z @ w)))))  # log error back to volatility
        for s in data:
            t = years[s] == y
            pred[s][t] = np.c_[(x[s][t] - mu) / sd, np.ones(t.sum())] @ w + bias
    return pred, target, base


def years_of(a):
    return np.array([dt.datetime.fromtimestamp(t, dt.timezone.utc).year for t in a[:, 0]])


def run(sym, a, sig, vol, delay=0, cost_x=1.0):
    """Net daily return of one market, and its trades. Position known at close i fills at open i+1."""
    c_trade, markup, pays = COST.get(sym, FX_COST)
    pos = np.clip(TARGET / (np.maximum(vol, 1e-4) * np.sqrt(per_year(sym))), 0, CAP) * sig
    pos = np.where(np.isfinite(pos), pos, 0.0)
    pos[:WARMUP] = 0
    # Move only on a real change (a tenth of a full position), as a person would.
    held, h = np.empty(len(pos)), 0.0
    for i, p in enumerate(pos):
        if p == 0 or p * h < 0 or abs(p - h) > .1 * max(abs(h), .1):
            h = p
        held[i] = h
    held = np.r_[np.zeros(delay), held[:len(held) - delay]]
    o, t = a[:, 1], a[:, 0]
    pnl = np.zeros(len(a))
    entry = held[:-2]                                  # decided at close i
    ret = o[2:] / o[1:-1] - 1                          # open i+1 to open i+2
    days = np.diff(t)[1:] / 86400
    rate = np.array([RATE[y] / 100 if pays else 0.0 for y in years_of(a)[1:-1]])
    fin = (np.abs(entry) * markup + entry * rate) * days / 365
    turn = np.abs(np.diff(np.r_[0.0, entry]))
    pnl[1:-1] = entry * ret - cost_x * (turn * c_trade) - fin * (1 if cost_x == 1 else 1.0) - (cost_x - 1) * np.abs(entry) * markup * days / 365
    side = np.r_[0, np.sign(entry), 0]
    cut = np.flatnonzero(np.r_[True, side[1:] != side[:-1]])
    trades = [(t[s], pnl[s:e].sum()) for s, e in zip(cut, np.r_[cut[1:], len(pnl)]) if side[s] != 0]
    return pnl, trades


def portfolio(data, sigs, vols, name, vname, **kw):
    """Equal weight over the markets trading that day; returns by calendar day."""
    acc, live, trades, each = {}, {}, [], {}
    for s, a in data.items():
        pnl, tr = run(s, a, sigs[name][s], vols[vname][s], **kw)
        yr = years_of(a)
        ok = (yr >= TEST_FROM) & (np.arange(len(a)) > WARMUP)
        for d, p in zip(a[ok, 0] // 86400, pnl[ok]):
            acc[d] = acc.get(d, 0) + p
            live[d] = live.get(d, 0) + 1
        tr = [x for x in tr if dt.datetime.fromtimestamp(x[0], dt.timezone.utc).year >= TEST_FROM]
        trades += [x[1] for x in tr]
        q = pnl[ok]
        each[s] = {"sharpe": round(float(q.mean() / (q.std() + 1e-12) * np.sqrt(per_year(s))), 2), "net": round(float(q.sum()), 3), "trades": len(tr)}
    # A market in the portfolio keeps its fixed share: weekend days hold only BTC.
    share = len(data)
    days = np.array(sorted(acc))
    first = {s: a[WARMUP, 0] // 86400 for s, a in data.items()}
    n_live = np.array([sum(f <= d for f in first.values()) for d in days])
    p = np.array([acc[d] for d in days]) / np.maximum(n_live, 1)
    y = np.array([dt.datetime.fromtimestamp(d * 86400, dt.timezone.utc).year for d in days])
    span = (days[-1] - days[0]) / 365.25
    eq = np.cumsum(p)
    by = {int(k): round(float(p[y == k].sum()), 4) for k in np.unique(y)}
    tr = np.array(trades)
    h = len(p) // 2
    return {"net": round(float(p.sum()), 4), "per_year": round(float(p.sum() / span), 4),
            "sharpe": round(float(p.sum() / span / (p.std() * np.sqrt(len(p) / span) + 1e-12)), 3),
            "max_dd": round(float(np.max(np.maximum.accumulate(eq) - eq)), 4), "trades": len(tr),
            "pf": round(float(tr[tr > 0].sum() / -tr[tr < 0].sum()), 3), "years_up": f"{sum(v > 0 for v in by.values())}/{len(by)}",
            "halves": [round(float(p[:h].sum()), 4), round(float(p[h:].sum()), 4)], "by_year": by, "markets": each, "share": share}


def selftest(data):
    """Cutting the future off must not change any signal or volatility already made."""
    for s, a in data.items():
        for cut in (len(a) - 1, len(a) - 137, len(a) // 2):
            for n in SIGNALS:
                assert np.array_equal(signal(n, a)[:cut], signal(n, a[:cut])), (s, n)
            assert np.allclose(ewma(returns(a))[:cut], ewma(returns(a[:cut])))
            assert np.allclose(vol_features(a)[:cut], vol_features(a[:cut]), equal_nan=True)
    full, _, _ = vol_model(data)
    end = dt.datetime(2020, 6, 1, tzinfo=dt.timezone.utc).timestamp()
    part, _, _ = vol_model({s: a[a[:, 0] < end] for s, a in data.items()})
    for s in data:
        n = len(part[s])
        assert np.allclose(full[s][:n], part[s], equal_nan=True), s
    print("selftest ok: no signal, volatility or forecast reads a later day")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default="build/trend_vol_experiment.json")
    ap.add_argument("--selftest", action="store_true")
    args = ap.parse_args()
    data = load()
    for s, a in data.items():
        r = returns(a)
        print(f"{s} {len(a)} days {years_of(a)[0]}-{years_of(a)[-1]} biggest day {np.abs(r).max():.3f}")
    if args.selftest:
        return selftest(data)
    pred, target, base = vol_model(data)
    print("\nvolatility, next 5 days: R2 of log volatility on unseen years (EWMA rescaled to its own mean)")
    vol_r2 = {}
    for s, a in data.items():
        ok = (years_of(a) >= TEST_FROM) & np.isfinite(pred[s]) & np.isfinite(target[s])
        y, ql = target[s][ok], lambda f: float(np.mean(np.exp(2 * (target[s][ok] - f)) - 2 * (target[s][ok] - f) - 1))
        sst = np.var(y)
        r2 = lambda f: float(1 - np.var(y - f) / sst)
        vol_r2[s] = {"ewma_r2": round(r2(base[s][ok]), 3), "model_r2": round(r2(pred[s][ok]), 3),
                     "ewma_qlike": round(ql(base[s][ok]), 3), "model_qlike": round(ql(pred[s][ok]), 3)}
        print(f"  {s} {vol_r2[s]}")
    sigs = {n: {s: signal(n, a) for s, a in data.items()} for n in SIGNALS}
    vols = {"EWMA": {s: np.exp(base[s]) for s in data}, "MODEL": {s: np.exp(pred[s]) for s in data}}
    res = {}
    for v in vols:
        for n in SIGNALS:
            r = portfolio(data, sigs, vols, n, v)
            r["late"] = portfolio(data, sigs, vols, n, v, delay=1)["net"]
            r["double_cost"] = portfolio(data, sigs, vols, n, v, cost_x=2.0)["net"]
            res[f"{n}/{v}"] = r
    for k, r in res.items():
        ctl = res["LONG/" + k.split("/")[1]]["sharpe"]
        up, of = map(int, r["years_up"].split("/"))
        why = [w for w, bad in [("net", r["net"] <= 0), ("trades", r["trades"] < 50), ("pf", r["pf"] < 1.10), ("years", up * 3 < of * 2),
                                ("halves", min(r["halves"]) <= 0), ("late", r["late"] <= 0), ("double cost", r["double_cost"] <= 0),
                                ("no better than LONG", r["sharpe"] <= ctl)] if bad]
        r["gate"] = "PASS" if not why else "FAIL: " + ", ".join(why)
        print(f"\n{k}: {r['gate']}\n  yearly {r['per_year']:.2%} sharpe {r['sharpe']} dd {r['max_dd']:.2%} trades {r['trades']} pf {r['pf']} years {r['years_up']} "
              f"halves {r['halves']} late {r['late']} double {r['double_cost']}\n  {r['by_year']}\n  " + " ".join(f"{s}:{m['sharpe']}" for s, m in r["markets"].items()))
    Path(args.out).write_text(json.dumps({"vol": vol_r2, "portfolio": res}, indent=1))


if __name__ == "__main__":
    main()
