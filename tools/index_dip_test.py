#!/usr/bin/env python3
"""Do the library's three long-only index dip strategies work on markets they were never tried on?

They are published rules, and on the S&P 500 and Nasdaq the library shows them
up over many years, but each failed its test for having been picked from
hundreds. New markets settle that. Fixed before the first run, nothing tuned:

  Rules    IBS     close in the bottom fifth of the day's range
           RSI2    2-day RSI under 10
           RED3    three lower closes in a row
           each only above the 200-day average; buy the next open. Stop 3 ATR
           (IBS) or 2.5 ATR; target 3R (IBS) or 2R; out on a close above the 5-day
           average (RED3: 2-day), IBS also after five days.
  Markets  eight index funds the library never used: Dow, Russell 2000,
           Britain, Japan, France, Hong Kong, Australia, Canada.
  Years    2009 to now, all after the 2008 book the RSI rule comes from.
  Costs    0.05% of price a round trip, a stop gapped through fills at the
           open, and every night pays 2.5% a year plus the US policy rate.
           Dividends are left out, which counts against the strategies.
  Pass     per rule, all markets together: the shipped evidence gate, better
           than buying on any day and holding as long (DRIFT), and up in at
           least 5 of the 8 markets.
  Proven   a pass whose monthly results are also more than 2.13 standard
           errors above 0 (5% over three rules; months, because the markets
           dip together).

    python tools/index_dip_test.py [--check]   # --check: the library's own S&P result, to test this file
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import sys
import time
import urllib.request
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parent.parent
CACHE = ROOT / "build/index_dip"
FUNDS = ["DIA", "IWM", "EWU", "EWJ", "EWQ", "EWH", "EWA", "EWC"]
RULES = {"IBS": (3.0, 3.0, 5, 5), "RSI2": (2.5, 2.0, 5, 0), "RED3": (2.5, 2.0, 2, 0)}
COST, MARKUP = 5e-4, 0.025
RATE = {2005: 3.2, 2006: 5.0, 2007: 5.0, 2008: 1.9, 2009: .2, 2010: .2, 2011: .1, 2012: .1, 2013: .1, 2014: .1, 2015: .1,
        2016: .4, 2017: 1.0, 2018: 1.8, 2019: 2.2, 2020: .4, 2021: .1, 2022: 1.7, 2023: 5.0, 2024: 5.1, 2025: 4.2, 2026: 3.7}


def fund(sym: str) -> np.ndarray:
    CACHE.mkdir(parents=True, exist_ok=True)
    p = CACHE / f"{sym}.json"
    if not p.exists():
        url = f"https://query1.finance.yahoo.com/v8/finance/chart/{sym}?period1=1167609600&period2={int(time.time())}&interval=1d"
        p.write_bytes(urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"}), timeout=60).read())
    d = json.loads(p.read_text())["chart"]["result"][0]
    q = d["indicators"]["quote"][0]
    a = np.array([d["timestamp"], q["open"], q["high"], q["low"], q["close"]], dtype=float).T
    return a[np.isfinite(a).all(1)]


def mean(x: np.ndarray, n: int) -> np.ndarray:
    out = np.full(len(x), np.nan)
    c = np.cumsum(np.r_[0.0, x])
    out[n - 1:] = (c[n:] - c[:-n]) / n
    return out


def rsi2(c: np.ndarray) -> np.ndarray:
    d = np.diff(c, prepend=c[0])
    up, dn, out = 0.0, 0.0, np.full(len(c), 50.0)
    for i in range(1, len(c)):
        up, dn = (up + max(d[i], 0)) / 2, (dn + max(-d[i], 0)) / 2
        out[i] = 100.0 * up / (up + dn) if up + dn > 0 else 50.0
    return out


def trades(a: np.ndarray, rule: str, start: float, financed: bool = True):
    """(entry time, R, drift R) of every trade, one at a time."""
    ts, o, h, l, c = a.T
    stop_atr, target, avg, days = RULES[rule]
    pc = np.r_[c[0], c[:-1]]
    atr = mean(np.maximum(h, pc) - np.minimum(l, pc), 14)
    long, quick = mean(c, 200), mean(c, avg)
    low = np.zeros(len(c), bool)
    if rule == "IBS":
        low = (c - l) < 0.2 * (h - l)
    elif rule == "RSI2":
        low = rsi2(c) < 10
    else:
        low[3:] = (c[3:] < c[2:-1]) & (c[2:-1] < c[1:-2]) & (c[1:-2] < c[:-3])
    go = low & (c > long) & (ts >= start)
    years = np.array([dt.datetime.fromtimestamp(t, tz=dt.timezone.utc).year for t in ts])
    out, i = [], 200
    while i < len(c) - 1:
        if not go[i]:
            i += 1
            continue
        e, risk = i + 1, stop_atr * atr[i]
        at = o[e]
        for j in range(e, len(c)):
            if o[j] <= at - risk:
                px = o[j]
            elif l[j] <= at - risk:
                px = at - risk
            elif h[j] >= at + target * risk:
                px = max(o[j], at + target * risk) if j > e else at + target * risk
            elif c[j] > quick[j] or (days and j - e + 1 >= days):
                px = c[j]
            else:
                continue
            break
        else:
            break
        nights = (ts[j] - ts[e]) / 86_400
        fee = COST * at + (nights * at * (MARKUP + RATE[years[e]] / 100) / 365 if financed else 0.0)
        k = np.flatnonzero((years == years[e]) & (np.arange(len(c)) + j - e < len(c)))
        drift = float(np.mean(c[k + j - e] / o[k] - 1)) * at
        out.append((ts[e], (px - at - fee) / risk, (drift - fee) / risk))
        i = j + 1
    return out


def judge(name: str, per: dict[str, list], need: int) -> None:
    sys.path.insert(0, str(ROOT / "tools"))
    import train_per_market_mtf as tm

    t = np.array([x for v in per.values() for x in v])
    r = t[:, 1]
    when = [dt.datetime.fromtimestamp(x, tz=dt.timezone.utc) for x in t[:, 0]]
    y = np.array([w.year for w in when])
    folds = [dict(calls=int((y == k).sum()), net_r=float(r[y == k].sum()), gross_win=float(r[(y == k) & (r > 0)].sum()),
                  gross_loss=float(-r[(y == k) & (r <= 0)].sum())) for k in sorted(set(y))]
    ok, why = tm.gate(0, 0, 0, [], folds)
    m = np.array([w.year * 12 + w.month for w in when])
    months = np.array([r[m == k].sum() for k in range(m.min(), m.max() + 1)])
    score = months.mean() / (months.std(ddof=1) / len(months) ** .5)
    up = sum(sum(x[1] for x in v) > 0 for v in per.values())
    beat = r.mean() > t[:, 2].mean()
    passed = ok and beat and up >= need
    print(f"\n{name}: {len(r)} trades, {r.sum():+.1f}R, each {r.mean():+.3f} (drift {t[:, 2].mean():+.3f}), PF "
          f"{r[r > 0].sum() / -r[r <= 0].sum():.2f}, years up {sum(f['net_r'] > 0 for f in folds)}/{len(folds)}, "
          f"markets up {up}/{len(per)}, monthly score {score:+.2f}: "
          f"{'PROVEN' if passed and score > 2.13 else 'PASS' if passed else 'FAIL'} ({why if not ok else 'no better than drift' if not beat else ''})")
    print("   " + "  ".join(f"{k} {sum(x[1] for x in v):+.1f}R/{len(v)}" for k, v in per.items()))


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true")
    a = ap.parse_args()
    if a.check:
        for s in ("sp500", "nas100"):
            b = np.genfromtxt(ROOT / f"data/bars/{s}_d1_broker_time.csv", delimiter=",", skip_header=1, usecols=range(5))
            for rule, since in (("IBS", 2018), ("RSI2", 2005), ("RED3", 2005)):
                x = trades(b, rule, dt.datetime(since, 1, 1, tzinfo=dt.timezone.utc).timestamp())
                r = np.array([v[1] for v in x])
                print(s, rule, since, len(r), "trades", f"{r.sum():+.1f}R", f"PF {r[r > 0].sum() / -r[r <= 0].sum():.2f}")
    else:
        since = dt.datetime(2009, 1, 1, tzinfo=dt.timezone.utc).timestamp()
        for rule in RULES:
            judge(rule, {f: trades(fund(f), rule, since) for f in FUNDS}, 5)
