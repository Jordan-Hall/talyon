#!/usr/bin/env python3
"""Do US real yields, the dollar or COT positioning call gold's next days?

One test, fixed on 23 Dec 2026 before the data was looked at:

  Signals  yield   short after the 10-year real yield (FRED DFII10) rose over 20
                   observations, long after it fell
           dollar  the same on the broad dollar index (FRED DTWEXBGS)
           cot     against the crowd: short when speculators' net share of open
                   interest (CFTC legacy, futures only) is in the top tenth of
                   its last 156 weeks, long in the bottom tenth, else flat
  Known    yields 2 business days after their date, the dollar 7 (it comes out
           weekly), COT 6 days after its Tuesday (the Monday after its Friday)
  Trade    decided and filled at the last price before 21:00 UTC
  Costs    0.03% of the price a round trip; 4.5% a year to hold a buy, nothing
           earned on a sell
  Pass     what the library had to: 50 trades, net above 0, profit factor 1.10,
           two thirds of years up, net above 0 before 2018, and better than
           holding its own average position throughout
  Proven   a pass with a t above the 5% level after TRIES tries, on daily returns
  Second   a pass is tried once on silver, same signals (COT on silver's own)
  Filter   the two gold H4 candidates, keeping only trades on yield's side. It
           helps when kept trades beat dropped ones at 2.5% (one-sided, 20,000
           shuffles) and the kept ones make money.

Results are in percent of price, not R: these rules have no stop.

    python tools/macro_test.py [XAUUSD|XAGUSD]
"""
import csv, datetime as dt, json, sys
from pathlib import Path
from statistics import NormalDist

import numpy as np

ROOT = Path(__file__).resolve().parent.parent
D, U = ROOT / "build/macro", ROOT / "build/untouched"
TRIES = 80  # 37 + 20 + 9 library cells, 2 live, 7 second markets and these 5
ROUND_TRIP, HOLD_BUY = 0.0003, 0.045
COT = {"XAUUSD": "088691", "XAGUSD": "084691"}
DAY = 86_400


def closes(market):
    """(day number, last price before 21:00 UTC) for each weekday."""
    m = np.memmap(U / f"{market}.f64", dtype="f8", mode="r").reshape(-1, 11)
    t = np.array(m[:, 0]).astype(np.int64) + 3 * 3600  # a day ends at 21:00
    day = t // DAY
    last = np.r_[np.flatnonzero(day[1:] != day[:-1]), len(day) - 1]
    keep = (day[last] + 3) % 7 < 5
    return day[last][keep], np.array(m[last, 4])[keep]


def number(d):
    return (dt.date.fromisoformat(d[:10]) - dt.date(1970, 1, 1)).days


def fred(name):
    rows = [(number(r[0]), float(r[1])) for r in list(csv.reader(open(D / f"{name}.csv")))[1:] if r[1] not in ("", ".")]
    return np.array([r[0] for r in rows]), np.array([r[1] for r in rows])


def trend(name, lag):
    d, v = fred(name)
    return np.busday_offset(d[20:].astype("datetime64[D]"), lag, roll="forward").astype(int), -np.sign(v[20:] - v[:-20])


def cot(market):
    rows = [r for r in json.load(open(D / "cot.json")) if r["cftc_contract_market_code"] == COT[market]]
    d = np.array([number(r["report_date_as_yyyy_mm_dd"]) for r in rows])
    n = np.array([(float(r["noncomm_positions_long_all"]) - float(r["noncomm_positions_short_all"])) / float(r["open_interest_all"]) for r in rows])
    s = np.zeros(len(n))
    for i in range(155, len(n)):
        rank = np.mean(n[i - 155:i + 1] <= n[i])
        s[i] = -1 if rank > 0.9 else 1 if rank <= 0.1 else 0
    return d[155:] + 6, s[155:]


def at(known, sig, days):
    i = np.searchsorted(known, days, side="right") - 1
    return np.where(i >= 0, sig[np.maximum(i, 0)], 0.0)


def judge(name, days, px, pos):
    first = np.flatnonzero(pos)[0]
    days, px, pos = days[first:], px[first:], pos[first:]
    move, gap, held = px[1:] / px[:-1] - 1, np.diff(days), pos[:-1]
    turn = np.abs(np.diff(np.r_[0, held]))
    r = held * move - turn * ROUND_TRIP / 2 - (held > 0) * HOLD_BUY * gap / 365
    year = np.array([dt.date.fromordinal(719163 + int(d)).year for d in days[1:]])
    trades = [x.sum() for x, h in zip(np.split(r, np.flatnonzero(np.diff(held)) + 1), np.split(held, np.flatnonzero(np.diff(held)) + 1)) if h[0]]
    win, loss = sum(x for x in trades if x > 0), -sum(x for x in trades if x <= 0)
    base = held.mean() * move - max(held.mean(), 0) * HOLD_BUY * gap / 365
    years = [r[year == y].sum() for y in np.unique(year)]
    t = r.mean() / (r.std(ddof=1) / len(r) ** .5)
    old, up = r[year < 2018].sum(), sum(y > 0 for y in years)
    checks = {"50 trades": len(trades) >= 50, "net": r.sum() > 0, "PF": loss > 0 and win / loss >= 1.10, "years": up >= 2 / 3 * len(years),
              "before 2018": old > 0, "beats holding": r.mean() > base.mean()}
    z, bad = NormalDist().inv_cdf(1 - 0.05 / TRIES), [k for k, v in checks.items() if not v]
    print(f"{name:<16} {len(trades):>4} trades {100 * r.sum():+7.1f}%  PF {win / loss if loss else 0:.2f}  years {up}/{len(years)}  before 2018 {100 * old:+.1f}%  "
          f"holding {100 * base.sum():+.1f}%  long {np.mean(held > 0):.0%} short {np.mean(held < 0):.0%}  t {t:+.1f} (needs {z:.2f})  "
          f"{'fail: ' + ', '.join(bad) if bad else 'PROVEN' if t > z else 'PASS'}")


def keep(strategy, known, sig):
    tr = json.load(open(U / f"XAUUSD_H4_{strategy}.json"))["trades"]
    s = at(known, sig, np.array([t["entered"] // DAY for t in tr]))
    r = np.array([t["r"] for t in tr])
    k = s == np.array([1 if str(t["side"]).lower() == "buy" else -1 for t in tr])
    gap, rng = r[k].mean() - r[~k].mean(), np.random.default_rng(1)
    p = np.mean([(lambda q: r[q].mean() - r[~q].mean())(rng.permutation(k)) >= gap for _ in range(20_000)])
    print(f"filter {strategy}: kept {k.sum()} at {r[k].mean():+.3f}R ({r[k].sum():+.1f}R), dropped {(~k).sum()} at {r[~k].mean():+.3f}R ({r[~k].sum():+.1f}R), "
          f"p {p:.3f}  {'HELPS' if p < 0.025 and r[k].sum() > 0 else 'no help shown'}")


if __name__ == "__main__":
    market = sys.argv[1] if len(sys.argv) > 1 else "XAUUSD"
    days, px = closes(market)
    signals = {"yield": trend("DFII10", 2), "dollar": trend("DTWEXBGS", 7), "cot": cot(market)}
    for name, (known, sig) in signals.items():
        judge(f"{market} {name}", days, px, at(known, sig, days))
    if market == "XAUUSD":
        for s in ("lib_breakout_confirmed_runner", "lib_bos_trend_runner"):
            keep(s, *signals["yield"])
