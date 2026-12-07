"""Published strategies the library does not offer, replayed as published on our own candles.

Settings are fixed before looking (no search). Costs are percent of price per round turn plus a
nightly swap on both sides. Passes only if: 30+ trades, profit factor 1.15+ overall and profit in
both halves, and t of 2+ on the trades (a lone pass needs about 3 after 20 tries). Run: python THIS
"""
import bisect
import csv
import datetime as dt
from collections import OrderedDict

COST = {"xauusd": 0.010, "nas100": 0.010, "sp500": 0.012, "ger40": 0.012}  # % per round turn
SWAP = {"xauusd": (-0.018, 0.004), "nas100": (-0.02, 0.0), "sp500": (-0.02, 0.0), "ger40": (-0.016, 0.0)}  # % a night


def load(m):
    days = OrderedDict()
    for r in csv.DictReader(open(f"data/bars/{m}_h1_broker_time.csv")):
        t = dt.datetime.fromtimestamp(int(r["time_broker"]), dt.timezone.utc)
        days.setdefault(t.date(), OrderedDict())[t.hour] = tuple(float(r[k]) for k in ("open", "high", "low", "close"))
    return [(d, b) for d, b in days.items() if len(b) >= 12]


def momentum(m, days):
    """Average sign of the 21, 63 and 252 day return, rebalanced weekly, held one week."""
    c = [list(b.values())[-1][3] for _, b in days]
    out = []
    for i in range(252, len(c) - 5, 5):
        s = sum(1 if c[i] > c[i - n] else -1 for n in (21, 63, 252)) / 3
        side = 1 if s > 0 else -1
        out.append((days[i][0], abs(s) * (side * (c[i + 5] / c[i] - 1) * 100 - COST[m] + 7 * SWAP[m][0 if side > 0 else 1])))
    return out


def noise(m, days, start, end):
    """Leave the 14-day average move from the open, checked hourly: ride to the close, out back inside."""
    hist, out = {}, []
    for i, (d, b) in enumerate(days):
        if start not in b or end not in b:
            continue
        o = b[start][0]
        prev = list(days[i - 1][1].values())[-1][3] if i else o
        up, dn, pos = max(o, prev), min(o, prev), None
        for h in range(start, end + 1):
            if h not in b:
                continue
            c, past = b[h][3], hist.setdefault(h, [])
            if len(past) >= 14:
                w = sum(past[-14:]) / 14
                hi, lo = up * (1 + w), dn * (1 - w)
                if pos and (c < hi if pos[0] > 0 else c > lo):
                    out.append((d, pos[0] * (c / pos[1] - 1) * 100 - COST[m]))
                    pos = None
                if not pos and h < end and (c > hi or c < lo):
                    pos = (1 if c > hi else -1, c)
            past.append(abs(c / o - 1))
        if pos:
            out.append((d, pos[0] * (b[end][3] / pos[1] - 1) * 100 - COST[m]))
    return out


def hold(m, days, start, end):
    """Buy at the start hour, sell at the end hour, same day."""
    return [(d, (b[end][3] / b[start][0] - 1) * 100 - COST[m]) for d, b in days if start in b and end in b]


def overnight(m, days):
    return [(days[i][0], (list(days[i + 1][1].values())[0][0] if 16 not in days[i + 1][1] else days[i + 1][1][16][0])
             / list(days[i][1].values())[-1][3] * 100 - 100 - COST[m] + SWAP[m][0]) for i in range(len(days) - 1)]


def month_turn(m, days):
    """Long from the second-last close of the month to the third close of the next."""
    c, out = [list(b.values())[-1][3] for _, b in days], []
    for i in range(1, len(days) - 3):
        if days[i][0].month != days[i + 1][0].month:
            out.append((days[i][0], (c[i + 3] / c[i - 1] - 1) * 100 - COST[m] + 6 * SWAP[m][0]))
    return out


def last_hour(m, days, first, last):
    """The first hour's direction, traded in the last hour."""
    out = []
    for i, (d, b) in enumerate(days[1:], 1):
        if first in b and last in b:
            r = b[first][3] / list(days[i - 1][1].values())[-1][3] - 1
            if r:
                out.append((d, (1 if r > 0 else -1) * (b[last][3] / b[last][0] - 1) * 100 - COST[m]))
    return out


def report(name, m, t):
    if not t:
        return
    r = [x for _, x in t]
    n = len(r)
    half = bisect.bisect([d for d, _ in t], t[0][0] + (t[-1][0] - t[0][0]) / 2)
    win, loss = sum(x for x in r if x > 0), -sum(x for x in r if x < 0)
    mean = sum(r) / n
    sd = (sum((x - mean) ** 2 for x in r) / max(1, n - 1)) ** .5
    ts = mean / sd * n ** .5 if sd else 0
    a, b = sum(r[:half]), sum(r[half:])
    ok = n >= 30 and loss and win / loss >= 1.15 and a > 0 and b > 0 and ts >= 2
    print(f"| {name} | {m} | {n} | {sum(r):+.1f}% | {win / loss if loss else 0:.2f} | {a:+.1f} / {b:+.1f} | {ts:.2f} | {'PASS' if ok else 'no'} |")


print("| Rule | Market | Trades | Total | PF | Halves | t | |\n|---|---|---|---|---|---|---|---|")
for m in COST:
    D = load(m)
    us = m != "ger40"
    s, e = (16, 22) if us else (10, 18)
    report("Time-series momentum 1/3/12 months", m, momentum(m, D))
    report("Noise area breakout (hourly)", m, noise(m, D, s, e))
    report("First hour predicts last", m, last_hour(m, D, s, e))
    report("Overnight hold", m, overnight(m, D))
    if m == "xauusd":
        report("Asian hours long", m, hold(m, D, 2, 9))
    else:
        report("Turn of the month", m, month_turn(m, D))
