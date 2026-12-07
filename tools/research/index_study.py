"""First look at index CFDs (SP500, NAS100, GER40) and gold on H1, 2024-2026.

Two rule sets, both with an ATR(14, H1) stop, a 2R target, breakeven at +0.8R,
one position at a time, cost = the bar's spread paid once, and a stop checked
before the target inside a bar (conservative):
  donchian N: close beyond the prior N-hour high/low
  pdhl:       first H1 close beyond the previous broker day's high/low
Results per calendar year, so a single good year cannot hide.
"""
import csv, collections

def load(sym):
    rows = list(csv.DictReader(open(f"data/bars/{sym}_h1_broker_time.csv")))
    return [(int(r["time_broker"]), float(r["open"]), float(r["high"]), float(r["low"]), float(r["close"]), int(r["spread"])) for r in rows]

POINT = 0.01

def atr(b, i, n=14):
    trs = [max(b[k][2] - b[k][3], abs(b[k][2] - b[k-1][4]), abs(b[k][3] - b[k-1][4])) for k in range(max(1, i - n + 1), i + 1)]
    return sum(trs) / len(trs)

def run(b, rule, n=24, stop_atr=1.5, tp_r=2.0, be_r=0.8):
    year_r = collections.defaultdict(list)
    i = max(n, 30); day_hl = {}
    days = collections.OrderedDict()
    for t, o, h, l, c, s in b:
        days.setdefault(t // 86400, []).append((h, l))
    dkeys = list(days)
    prev_of = {dkeys[k]: (max(x[0] for x in days[dkeys[k-1]]), min(x[1] for x in days[dkeys[k-1]])) for k in range(1, len(dkeys))}
    traded_day = set()
    while i < len(b) - 1:
        t, o, h, l, c, s = b[i]
        side = 0
        if rule == "donchian":
            hi = max(x[2] for x in b[i-n:i]); lo = min(x[3] for x in b[i-n:i])
            side = 1 if c > hi else (-1 if c < lo else 0)
        else:
            d = t // 86400
            if d in prev_of and d not in traded_day:
                ph, pl = prev_of[d]
                side = 1 if c > ph and b[i-1][4] <= ph else (-1 if c < pl and b[i-1][4] >= pl else 0)
                if side: traded_day.add(d)
        if not side:
            i += 1; continue
        a = atr(b, i); entry = c; risk = stop_atr * a; stop = entry - side * risk; tp = entry + side * tp_r * risk
        cost = s * POINT / risk  # in R
        r = None; moved = False; j = i + 1
        while j < len(b) and j < i + 120:
            _, _, hh, ll, cc, _ = b[j]
            adverse = ll if side > 0 else hh; fav = hh if side > 0 else ll
            if (side > 0 and adverse <= stop) or (side < 0 and adverse >= stop):
                r = side * (stop - entry) / risk; break
            if (side > 0 and fav >= tp) or (side < 0 and fav <= tp):
                r = tp_r; break
            if not moved and side * (fav - entry) >= be_r * risk:
                stop = entry + side * 0.05 * risk; moved = True
            j += 1
        if r is None:
            r = side * (b[min(j, len(b)-1)][4] - entry) / risk
        import datetime as dt
        year_r[dt.datetime.utcfromtimestamp(t).year].append(r - cost)
        i = j + 1
    return year_r

print(f"{'symbol':8}{'rule':12}" + "".join(f"{y:>16}" for y in (2024, 2025, 2026)) + f"{'all':>16}")
for sym in ("nas100", "sp500", "ger40", "xauusd"):
    b = load(sym)
    for rule, n in (("donchian", 12), ("donchian", 24), ("donchian", 48), ("pdhl", 0)):
        yr = run(b, rule, n=n or 24)
        cells = []
        allr = []
        for y in (2024, 2025, 2026):
            v = yr.get(y, []); allr += v
            cells.append(f"{sum(v):6.1f}R n={len(v):3}" if v else "-")
        cells.append(f"{sum(allr):6.1f}R n={len(allr):3}")
        print(f"{sym:8}{(rule + (str(n) if n else '')):12}" + "".join(f"{c:>16}" for c in cells))
