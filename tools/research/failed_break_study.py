"""Failed break of a previous day/week/month level -> trade back to the 50% (mid).

    python tools/research/failed_break_study.py

A candle on the chart timeframe trades beyond the previous broker day's, week's
or month's high (or low). The NEXT candle fails to continue: it makes no new
extreme and closes back inside the previous range. Enter at that close, stop
just beyond the failed extreme, target the previous range's mid (50%), its
opposite end, or a fixed R. One setup per level per period. Costs: the bar's
spread. Inside a bar the stop is assumed hit before the target. Results per
calendar year so one good year cannot hide. Levels are always the PREVIOUS
calendar period (broker days; Monday-Friday weeks; calendar months).
"""
from __future__ import annotations
import csv, collections, datetime as dt, json, pathlib, sys

POINT = 0.01
DATA = pathlib.Path("data/bars")


def load(sym, tf):
    p = DATA / f"{sym}_{tf}_broker_time.csv"
    out = []
    for r in csv.DictReader(open(p)):
        out.append((int(r["time_broker"]), float(r["open"]), float(r["high"]), float(r["low"]), float(r["close"]), int(r["spread"])))
    return out


def period_levels(d1):
    """For each broker date: previous day, previous week, previous month H/L/M."""
    days = [(dt.datetime.utcfromtimestamp(t).date(), h, l) for t, o, h, l, c, s in d1]
    by_week = collections.OrderedDict(); by_month = collections.OrderedDict()
    for d, h, l in days:
        wk = d.isocalendar()[:2]; mo = (d.year, d.month)
        a = by_week.setdefault(wk, [h, l]); a[0] = max(a[0], h); a[1] = min(a[1], l)
        b = by_month.setdefault(mo, [h, l]); b[0] = max(b[0], h); b[1] = min(b[1], l)
    weeks = list(by_week); months = list(by_month)
    lv = {}
    for i, (d, h, l) in enumerate(days):
        if i == 0:
            continue
        ph, pl = days[i - 1][1], days[i - 1][2]
        wk = d.isocalendar()[:2]; mo = (d.year, d.month)
        wi = weeks.index(wk); mi = months.index(mo)
        e = {"D": (ph, pl)}
        if wi > 0: e["W"] = tuple(by_week[weeks[wi - 1]])
        if mi > 0: e["M"] = tuple(by_month[months[mi - 1]])
        lv[d] = e
    return lv


def atr(b, i, n=14):
    trs = [max(b[k][2] - b[k][3], abs(b[k][2] - b[k - 1][4]), abs(b[k][3] - b[k - 1][4])) for k in range(max(1, i - n + 1), i + 1)]
    return sum(trs) / len(trs)


def run(sym, periods=("D", "W", "M"), mode="test", target="mid", min_rr=0.0, tf="h1"):
    bars = load(sym, tf); lv = period_levels(load(sym, "d1"))
    res = collections.defaultdict(list); used = set()
    i = 20
    while i < len(bars) - 2:
        t, o, h, l, c, s = bars[i]
        d = dt.datetime.utcfromtimestamp(t).date()
        e = lv.get(d)
        if not e:
            i += 1; continue
        took = False
        for p in periods:
            if p not in e:
                continue
            ph, pl = e[p]; mid = (ph + pl) / 2
            key = (p, d if p == "D" else (d.isocalendar()[:2] if p == "W" else (d.year, d.month)))
            for side, lvl in (("short", ph), ("long", pl)):
                if (key, side) in used:
                    continue
                broke = (h > lvl if side == "short" else l < lvl)
                if not broke:
                    continue
                if mode == "close" and not (c > lvl if side == "short" else c < lvl):
                    continue
                if mode == "test" and (c > lvl if side == "short" else c < lvl):
                    pass  # a wick test or a close beyond both count as the break here
                n_ = bars[i + 1]
                fail = (n_[2] <= h and n_[4] < lvl) if side == "short" else (n_[3] >= l and n_[4] > lvl)
                used.add((key, side))
                if not fail:
                    continue
                entry = n_[4]; a = atr(bars, i + 1)
                stop = (max(h, n_[2]) + 0.1 * a) if side == "short" else (min(l, n_[3]) - 0.1 * a)
                risk = abs(stop - entry)
                if risk <= 0:
                    continue
                sg = -1 if side == "short" else 1
                tgt = {"mid": mid, "opposite": pl if side == "short" else ph,
                       "1R": entry + sg * risk, "2R": entry + sg * 2 * risk}[target]
                if sg * (tgt - entry) <= 0:
                    continue
                if sg * (tgt - entry) / risk < min_rr:
                    continue
                r = None; j = i + 2
                while j < len(bars) and j < i + 2 + 120:
                    _, _, hh, ll, cc, _ = bars[j]
                    if (side == "short" and hh >= stop) or (side == "long" and ll <= stop):
                        r = -1.0; break
                    if (side == "short" and ll <= tgt) or (side == "long" and hh >= tgt):
                        r = sg * (tgt - entry) / risk; break
                    j += 1
                if r is None:
                    r = sg * (bars[min(j, len(bars) - 1)][4] - entry) / risk
                r -= n_[5] * POINT / risk
                res[dt.datetime.utcfromtimestamp(t).year].append((r, p))
                took = True
        i += 2 if took else 1
    return res


def fmt(res):
    allr = [x for v in res.values() for x, _ in v]
    if not allr:
        return "no trades"
    w = sum(x for x in allr if x > 0); l = -sum(x for x in allr if x < 0)
    yrs = " ".join(f"{y}:{sum(x for x, _ in res[y]):+.1f}({len(res[y])})" for y in sorted(res))
    return f"n={len(allr):4} sum {sum(allr):+7.1f}R avg {sum(allr)/len(allr):+.3f} PF {w/l if l else 0:.2f} win {100*sum(x>0 for x in allr)/len(allr):.0f}% | {yrs}"


if __name__ == "__main__":
    out = {}
    for sym in ("xauusd", "nas100", "ger40", "sp500"):
        print(f"\n######## {sym.upper()} (H1, 2024-2026)")
        for periods in (("D",), ("W",), ("M",), ("D", "W", "M")):
            for target in ("mid", "opposite", "1R", "2R"):
                for min_rr in (0.0, 1.0):
                    if target in ("1R", "2R") and min_rr:
                        continue
                    res = run(sym, periods, "test", target, min_rr)
                    tag = f"{'+'.join(periods):6} -> {target:8} minRR {min_rr:.0f}"
                    s = fmt(res); out[f"{sym}|{tag}"] = s
                    print(f"  {tag}  {s}")
    pathlib.Path("data/review").mkdir(parents=True, exist_ok=True)
    json.dump(out, open("data/review/failed_break_study.json", "w"), indent=1)
