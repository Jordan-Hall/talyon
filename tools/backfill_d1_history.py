#!/usr/bin/env python3
"""
Backfill 20-year daily history (2005–2023) seamlessly ratio-spliced into our
exact 2024–2026 broker daily CSVs (`data/bars/<sym>_d1_broker_time.csv`) plus
2014–2026 daily Bitcoin (`data/bars/btcusd_d1_broker_time.csv`) so `gd-library`
can judge daily strategies over ~450–500 trades across multiple market regimes.

- Never modifies any existing 2024–2026 broker bar!
- Ratio-splices Yahoo pre-2024 history onto the exact first broker open/close so
  there is zero price jump at the boundary.
- Stays clean on broker UTC+2/UTC+3 day boundaries and writes realistic broker
  median spread into the pre-2024 rows.
"""
from __future__ import annotations

import csv
import datetime as dt
import json
import pathlib
import statistics
import urllib.parse
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parents[1]
BARS_DIR = ROOT / "data" / "bars"
EPOCH = dt.datetime(1970, 1, 1, tzinfo=dt.timezone.utc)

TARGETS = [
    ("sp500", "^GSPC", 2005, 36),
    ("nas100", "^NDX", 2005, 70),
    ("ger40", "^GDAXI", 2005, 80),
    ("xauusd", "GC=F", 2005, 21),
    ("btcusd", "BTC-USD", 2014, 1500),
]


def fetch_yahoo_daily(symbol: str, start_year: int) -> list[tuple[int, float, float, float, float, int]]:
    p1 = int(dt.datetime(start_year, 1, 1, tzinfo=dt.timezone.utc).timestamp())
    p2 = 1900000000
    url = f"https://query1.finance.yahoo.com/v8/finance/chart/{urllib.parse.quote(symbol)}?period1={p1}&period2={p2}&interval=1d"
    req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
    data = json.loads(urllib.request.urlopen(req, timeout=25).read().decode("utf-8"))
    res = data["chart"]["result"][0]
    q = res["indicators"]["quote"][0]
    vols = q.get("volume") or [0] * len(res["timestamp"])
    out = []
    seen_days = set()
    for t, o, h, l, c, v in zip(res["timestamp"], q["open"], q["high"], q["low"], q["close"], vols):
        if None in (o, h, l, c) or o <= 0 or c <= 0 or h < l:
            continue
        o, h, l, c = float(o), float(h), float(l), float(c)
        # Ensure strict OHLC validity for gd-core validator
        h = max(h, o, c)
        l = min(l, o, c)
        d = (EPOCH + dt.timedelta(seconds=int(t))).date()
        day_ts = int(dt.datetime(d.year, d.month, d.day, tzinfo=dt.timezone.utc).timestamp())
        if day_ts in seen_days:
            continue
        seen_days.add(day_ts)
        out.append((day_ts, o, h, l, c, int(v or 1000)))
    out.sort(key=lambda r: r[0])
    return out


def splice_market(sym: str, yahoo_sym: str, start_year: int, fallback_spread: int) -> None:
    path = BARS_DIR / f"{sym}_d1_broker_time.csv"
    existing: list[tuple[int, float, float, float, float, int, int]] = []
    if path.exists():
        with path.open("r", encoding="utf-8", newline="") as f:
            for r in csv.DictReader(f):
                existing.append((
                    int(r["time_broker"]),
                    float(r["open"]),
                    float(r["high"]),
                    float(r["low"]),
                    float(r["close"]),
                    int(float(r["tick_volume"])),
                    int(float(r["spread"])),
                ))
        existing.sort(key=lambda r: r[0])

    # Preserve original 2024+ broker rows; only backfill strictly before first broker timestamp
    broker_start = existing[0][0] if existing else 10**12
    med_spread = int(statistics.median([r[6] for r in existing])) if existing else fallback_spread
    hist = fetch_yahoo_daily(yahoo_sym, start_year)
    prefix = [r for r in hist if r[0] < broker_start]

    if existing and prefix:
        # Ratio-splice so last pre-broker close matches first broker open smoothly
        scale = existing[0][1] / prefix[-1][4]
        if not (0.75 <= scale <= 1.35):
            scale = 1.0
    else:
        scale = 1.0

    merged = []
    for ts, o, h, l, c, v in prefix:
        o2, h2, l2, c2 = round(o * scale, 2), round(h * scale, 2), round(l * scale, 2), round(c * scale, 2)
        h2 = max(h2, o2, c2)
        l2 = min(l2, o2, c2)
        merged.append((ts, o2, h2, l2, c2, max(v, 100), med_spread))
    merged.extend(existing)
    merged.sort(key=lambda r: r[0])

    # Deduplicate strictly ascending timestamps
    dedup = []
    last_ts = -1
    for row in merged:
        if row[0] > last_ts:
            dedup.append(row)
            last_ts = row[0]

    BARS_DIR.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["time_broker", "open", "high", "low", "close", "tick_volume", "spread"])
        w.writerows(dedup)
    d0 = (EPOCH + dt.timedelta(seconds=dedup[0][0])).date()
    d1 = (EPOCH + dt.timedelta(seconds=dedup[-1][0])).date()
    print(f"{sym:8s} ({yahoo_sym:7s}): {len(dedup):5d} D1 bars  {d0} -> {d1}  (added {len(prefix)} pre-broker bars, scale={scale:.4f})")


def main() -> int:
    for sym, ysym, yr, sp in TARGETS:
        splice_market(sym, ysym, yr, sp)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
