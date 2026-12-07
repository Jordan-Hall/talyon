"""Do prior day / week / month high, low and middle make gold react?

For every broker day, take the levels known at its open (previous day, week
and month H/L/M). At the first M1 touch of each level that day, measure what
happens next: did price reject it by at least `k` x ATR before going `k` x ATR
through it? Compare with control levels placed at random offsets around the
day's open, touched the same way. Broker days start 21:00 UTC (summer) /
22:00 UTC (winter): approximated with New York 17:00 via a fixed rule below.
"""
import csv, sqlite3, collections, random, datetime as dt

random.seed(7)
bars = {}
for row in csv.DictReader(open("data/xauusd_m1.csv")):
    bars[int(row["timestamp"])] = (float(row["high"]), float(row["low"]), float(row["close"]))
db = sqlite3.connect("data/review/live-2026-11-11/snap-bars.db")
for t, h, l, c in db.execute("select time,high,low,close from bars where symbol='XAUUSD' and tf='M1'"):
    bars[t] = (h, l, c)
ts = sorted(bars)
print("M1 bars", len(ts), dt.datetime.utcfromtimestamp(ts[0]), "->", dt.datetime.utcfromtimestamp(ts[-1]))


def ny_dst(d: dt.date) -> bool:  # US DST: 2nd Sun Mar .. 1st Sun Nov
    def nth_sunday(y, m, n):
        first = dt.date(y, m, 1)
        return first + dt.timedelta(days=(6 - first.weekday()) % 7 + 7 * (n - 1))
    return nth_sunday(d.year, 3, 2) <= d < nth_sunday(d.year, 11, 1)


def trading_date(t: int) -> dt.date:
    u = dt.datetime.utcfromtimestamp(t)
    roll = 21 if ny_dst(u.date()) else 22
    return (u + dt.timedelta(hours=24 - roll)).date()


days = collections.OrderedDict()
for t in ts:
    days.setdefault(trading_date(t), []).append(t)
days = collections.OrderedDict((d, v) for d, v in days.items() if d.weekday() < 5 and len(v) > 600)
dlist = list(days)


def hl(tlist):
    return max(bars[t][0] for t in tlist), min(bars[t][1] for t in tlist)


def daily_atr(i, n=14):
    rng = [hl(days[dlist[j]]) for j in range(max(0, i - n), i)]
    return sum(h - l for h, l in rng) / len(rng) if rng else None


res = collections.defaultdict(lambda: collections.Counter())
K = 0.15  # fraction of daily ATR (~6 USD on a 40 USD day)
for i in range(25, len(dlist)):
    d = dlist[i]
    atr = daily_atr(i)
    prev = days[dlist[i - 1]]
    wk = [t for j in range(i) for t in days[dlist[j]] if dlist[j].isocalendar()[:2] == (dlist[i] - dt.timedelta(days=7)).isocalendar()[:2]]
    mo = [t for j in range(i) for t in days[dlist[j]] if (dlist[j].year, dlist[j].month) == ((d.replace(day=1) - dt.timedelta(days=1)).year, (d.replace(day=1) - dt.timedelta(days=1)).month)]
    lv = {}
    for name, tl in (("D", prev), ("W", wk), ("M", mo)):
        if tl:
            h, l = hl(tl)
            lv[f"P{name}H"], lv[f"P{name}L"], lv[f"P{name}M"] = h, l, (h + l) / 2
    o = bars[days[d][0]][2]
    for n in range(6):
        lv[f"RAND{n}"] = o + random.uniform(-0.8, 0.8) * atr
    tlist = days[d]
    for name, level in lv.items():
        # first touch from either side
        side = None
        for k, t in enumerate(tlist):
            h, l, c = bars[t]
            if l <= level <= h and k > 0:
                pc = bars[tlist[k - 1]][2]
                side = "from_below" if pc < level else "from_above"
                start = k
                break
        if side is None:
            continue
        # outcome: rejection (move K*atr away back to the side it came from) vs break (K*atr through)
        out = "none"
        for t in tlist[start + 1:start + 240]:
            h, l, c = bars[t]
            if side == "from_below":
                if h >= level + K * atr: out = "break"; break
                if l <= level - K * atr: out = "reject"; break
            else:
                if l <= level - K * atr: out = "break"; break
                if h >= level + K * atr: out = "reject"; break
        key = "RANDOM" if name.startswith("RAND") else name
        res[key][out] += 1

print(f"\nFirst touch per day, outcome within 4h; move threshold {K} x daily ATR\n")
print(f"{'level':8}{'touches':>9}{'reject%':>9}{'break%':>8}{'neither%':>10}")
for k in ["PDH", "PDL", "PDM", "PWH", "PWL", "PWM", "PMH", "PML", "PMM", "RANDOM"]:
    c = res[k]; n = sum(c.values())
    if n:
        print(f"{k:8}{n:>9}{100*c['reject']/n:>9.0f}{100*c['break']/n:>8.0f}{100*c['none']/n:>10.0f}")
