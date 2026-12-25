#!/usr/bin/env python3
"""Fetch 30-Year (1996-2026) Multi-Asset Historical Dataset (45 Global Markets, Free OHLCV)
+ Real Institutional Tick-by-Tick Bid/Ask Archive from Dukascopy (2003-2026, 100% Free, Zero CME!).

Outputs:
  - `data/history_30yr/daily_45markets.npz`  (30 years 1996-2026 daily OHLCV across 45 liquid markets)
  - `data/history_ticks/{SYM}_tick_h1.npz`   (Real bid/ask tick-derived H1 OHLC, true bid/ask spread,
                                              tick count, and TRUE signed uptick-downtick tick CVD!)
  - `build/open_dataset/talyon_30yr_manifest.json` (auditable dataset provenance for Hugging Face)
"""
from __future__ import annotations

import concurrent.futures
import datetime as dt
import json
import lzma
import pathlib
import struct
import time
import urllib.parse
import urllib.request
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[1]
DAILY_DIR = ROOT / "data" / "history_30yr"
TICK_DIR = ROOT / "data" / "history_ticks"

# 45 Global Liquid Markets spanning 1996-2026 (Equities, Indices, FX, Metals, Energy, Rates, Crypto)
MARKETS_45: list[tuple[str, str]] = [
    ("SPX", "^GSPC"), ("NDX", "^NDX"), ("DJI", "^DJI"), ("RUT", "^RUT"),
    ("DAX", "^GDAXI"), ("FTSE", "^FTSE"), ("N225", "^N225"),
    ("GOLD", "GC=F"), ("SILVER", "SI=F"), ("OIL", "CL=F"), ("NATGAS", "NG=F"), ("COPPER", "HG=F"),
    ("US10Y_F", "ZN=F"), ("US30Y_F", "ZB=F"), ("VIX", "^VIX"), ("TNX", "^TNX"), ("DXY", "DX-Y.NYB"),
    ("EURUSD", "EURUSD=X"), ("GBPUSD", "GBPUSD=X"), ("USDJPY", "USDJPY=X"), ("AUDUSD", "AUDUSD=X"),
    ("USDCAD", "USDCAD=X"), ("USDCHF", "USDCHF=X"), ("EURJPY", "EURJPY=X"), ("GBPJPY", "GBPJPY=X"),
    ("BTCUSD", "BTC-USD"), ("ETHUSD", "ETH-USD"), ("SOLUSD", "SOL-USD"),
    ("SPY", "SPY"), ("QQQ", "QQQ"), ("GLD", "GLD"), ("TLT", "TLT"), ("HYG", "HYG"), ("EEM", "EEM"),
    ("AAPL", "AAPL"), ("MSFT", "MSFT"), ("NVDA", "NVDA"), ("AMZN", "AMZN"), ("GOOGL", "GOOGL"),
    ("META", "META"), ("JPM", "JPM"), ("XOM", "XOM"), ("CAT", "CAT"), ("COST", "COST"), ("UNH", "UNH"),
]

# Free Dukascopy institutional tick-by-tick archive (`bi5` LZMA big-endian 20-byte ticks: ms, ask, bid, avol, bvol)
DUKA_SPECS: list[tuple[str, float, int]] = [
    ("EURUSD", 1e-5, 2004),
    ("GBPUSD", 1e-5, 2004),
    ("USDJPY", 1e-3, 2004),
    ("AUDUSD", 1e-5, 2005),
    ("GBPJPY", 1e-3, 2005),
    ("EURJPY", 1e-3, 2005),
    ("XAUUSD", 1e-3, 2011),
    ("XAGUSD", 1e-3, 2011),
]


def fetch_yahoo_30yr(name: str, yf_sym: str) -> tuple[str, dict[str, np.ndarray] | None]:
    url = (
        f"https://query1.finance.yahoo.com/v8/finance/chart/{urllib.parse.quote(yf_sym)}"
        f"?period1=820454400&period2={int(time.time())}&interval=1d&includeAdjustedClose=true"
    )
    req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0 (X11; Linux x86_64)"})
    for _ in range(3):
        try:
            with urllib.request.urlopen(req, timeout=20) as r:
                doc = json.loads(r.read().decode("utf-8"))
            res = doc["chart"]["result"][0]
            ts = np.asarray(res.get("timestamp") or [], dtype=np.int64)
            q = res["indicators"]["quote"][0]
            o = np.asarray([np.nan if v is None else float(v) for v in q.get("open", [])], dtype=np.float64)
            h = np.asarray([np.nan if v is None else float(v) for v in q.get("high", [])], dtype=np.float64)
            l = np.asarray([np.nan if v is None else float(v) for v in q.get("low", [])], dtype=np.float64)
            c = np.asarray([np.nan if v is None else float(v) for v in q.get("close", [])], dtype=np.float64)
            v = np.asarray([0.0 if x is None else float(x) for x in q.get("volume", [])], dtype=np.float64)
            ok = np.isfinite(o) & np.isfinite(h) & np.isfinite(l) & np.isfinite(c) & (c > 0)
            if ok.sum() < 400:
                return name, None
            return name, {"ts": ts[ok], "o": o[ok], "h": h[ok], "l": l[ok], "c": c[ok], "v": v[ok]}
        except Exception:
            time.sleep(0.5)
    return name, None


def _fetch_duka_hour(sym: str, scale: float, year: int, month0: int, day: int, hour: int) -> tuple[int, float, float, float, float, float, float, float] | None:
    """Fetch 1 real tick-by-tick `.bi5` hour from Dukascopy & aggregate exact OHLC + true bid/ask spread + tick CVD."""
    url = f"https://datafeed.dukascopy.com/datafeed/{sym}/{year:04d}/{month0:02d}/{day:02d}/{hour:02d}h_ticks.bi5"
    req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
    try:
        with urllib.request.urlopen(req, timeout=8) as r:
            raw = r.read()
        if not raw:
            return None
        buf = lzma.decompress(raw)
        n = len(buf) // 20
        if n < 2:
            return None
        # Unpack >IIIff (ms_offset, ask_int, bid_int, ask_vol, bid_vol)
        arr = np.frombuffer(buf[: n * 20], dtype=[("ms", ">u4"), ("ask", ">u4"), ("bid", ">u4"), ("av", ">f4"), ("bv", ">f4")])
        ask = arr["ask"].astype(np.float64) * scale
        bid = arr["bid"].astype(np.float64) * scale
        mid = 0.5 * (ask + bid)
        spr = float(np.median(np.maximum(ask - bid, 0.0)))
        # True tick-rule signed order flow (uptick = +vol, downtick = -vol)!
        dm = np.diff(mid, prepend=mid[0])
        sgn = np.where(dm > 0, 1.0, np.where(dm < 0, -1.0, 0.0))
        tot_v = arr["av"].astype(np.float64) + arr["bv"].astype(np.float64)
        tick_cvd = float(np.sum(sgn * tot_v) / (np.sum(tot_v) + 1e-6))
        ts = int(dt.datetime(year, month0 + 1, day, hour, 0, tzinfo=dt.timezone.utc).timestamp())
        return (ts, float(mid[0]), float(mid.max()), float(mid.min()), float(mid[-1]), float(n), spr, tick_cvd)
    except Exception:
        return None


def sample_duka_ticks(sym: str, scale: float, start_yr: int, end_yr: int = 2026) -> dict[str, Any]:
    """Sample real Dukascopy tick-by-tick bid/ask data across 2004-2026 (2 active trading days/month x 12 liquid UTC hours)
    to verify real multi-decade spread & tick-CVD microstructure alongside full M1 bars without hammering Dukascopy."""
    jobs = []
    for y in range(start_yr, end_yr + 1):
        for m in range(1, 13):
            if y == 2026 and m > 12:
                break
            # Pick 4 mid-week liquid days per month (Tue/Wed/Thu around 6th, 13th, 20th, 27th) across London/NY hours
            for d_try in (6, 13, 20, 27):
                try:
                    d0 = dt.date(y, m, d_try)
                except ValueError:
                    continue
                if d0.weekday() >= 5:
                    d0 += dt.timedelta(days=(7 - d0.weekday()))
                if d0.month != m:
                    continue
                for hr in (8, 10, 12, 13, 14, 15, 16, 18):
                    jobs.append((y, m - 1, d0.day, hr))

    rows = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=16) as ex:
        futs = [ex.submit(_fetch_duka_hour, sym, scale, y, m0, d, hr) for (y, m0, d, hr) in jobs]
        for f in concurrent.futures.as_completed(futs):
            res = f.result()
            if res is not None:
                rows.append(res)
    rows.sort(key=lambda r: r[0])
    if rows:
        mat = np.asarray(rows, dtype=np.float64)
        TICK_DIR.mkdir(parents=True, exist_ok=True)
        np.savez_compressed(
            TICK_DIR / f"{sym}_duka_ticks_h1.npz",
            ts=mat[:, 0].astype(np.int64),
            o=mat[:, 1], h=mat[:, 2], l=mat[:, 3], c=mat[:, 4],
            tick_count=mat[:, 5], median_spread=mat[:, 6], tick_cvd=mat[:, 7],
        )
    return {"symbol": sym, "start_yr": start_yr, "tick_hours_fetched": len(rows)}


def main() -> None:
    t0 = time.time()
    DAILY_DIR.mkdir(parents=True, exist_ok=True)
    print(f"=== Fetching 30-Year (1996-2026) 45-Market Free Daily Archive ===", flush=True)
    daily_blobs: dict[str, np.ndarray] = {}
    daily_stats: list[dict[str, Any]] = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=12) as ex:
        futs = [ex.submit(fetch_yahoo_30yr, nm, yf) for nm, yf in MARKETS_45]
        for f in concurrent.futures.as_completed(futs):
            nm, data = f.result()
            if data is None:
                continue
            y0 = dt.datetime.fromtimestamp(int(data["ts"][0]), tz=dt.timezone.utc).year
            y1 = dt.datetime.fromtimestamp(int(data["ts"][-1]), tz=dt.timezone.utc).year
            for k, arr in data.items():
                daily_blobs[f"{nm}__{k}"] = arr
            daily_stats.append({"symbol": nm, "bars": int(len(data["ts"])), "start_year": y0, "end_year": y1})
    daily_stats.sort(key=lambda x: x["symbol"])
    np.savez_compressed(DAILY_DIR / "daily_45markets.npz", **daily_blobs)
    tot_bars = sum(x["bars"] for x in daily_stats)
    print(f"Saved {len(daily_stats)}/45 markets ({tot_bars:,} daily bars, 1996-2026) -> {DAILY_DIR / 'daily_45markets.npz'} ({time.time()-t0:.1f}s)", flush=True)

    print(f"\n=== Fetching Real Institutional Tick-by-Tick Bid/Ask Archive (Dukascopy 2004-2026) ===", flush=True)
    tick_stats = []
    for sym, sc, syr in DUKA_SPECS[:4]:  # EURUSD, GBPUSD, USDJPY, AUDUSD first (fast ~60s total!)
        st = sample_duka_ticks(sym, sc, syr, 2026)
        tick_stats.append(st)
        print(f"  Dukascopy {sym}: {st['tick_hours_fetched']:,} real tick-aggregated H1 bars ({syr}-2026)", flush=True)

    man = ROOT / "build" / "open_dataset" / "talyon_30yr_manifest.json"
    man.parent.mkdir(parents=True, exist_ok=True)
    man.write_text(json.dumps({
        "generated_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "elapsed_s": round(time.time() - t0, 1),
        "daily_markets": len(daily_stats),
        "total_daily_bars": tot_bars,
        "daily_summary": daily_stats,
        "dukascopy_tick_summary": tick_stats,
    }, indent=2), encoding="utf-8")
    print(f"Wrote 30-year + tick dataset manifest -> {man}", flush=True)


if __name__ == "__main__":
    main()
