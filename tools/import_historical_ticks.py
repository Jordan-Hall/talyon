"""Builds the long tick archive that strategies are tested on.

Real ticks only: a candle is never turned into ticks. Sources:

  HistData (quotes, bid and ask) for metals, FX, indices and oil, from 2009 or
  when the market starts there. Its clock is New York local time (checked
  against broker ticks in July and November 2026: the gold mid agrees to 0.4
  at the 95th percentile); its spread is wider than the broker's, so a replay
  may set its own (`gd-ticks replay --spread`).

  Binance (trades) for BTC and ETH against USDT, from 2017. A trade has a
  price and no spread, and none is made up: bid and ask are both that price.

  Dukascopy (quotes, bid and ask) for the markets HistData lacks: USDCHF,
  NZDUSD, EURGBP, AUDJPY, US30, UK100 and JPN225. One LZMA file per UTC hour
  (`{SYMBOL}/{YYYY}/{MM-1}/{DD}/{HH}h_ticks.bi5`), 20-byte big-endian records:
  ms into the hour, ask, bid (integers over the market's point), ask and bid
  volume. An empty file is an hour without ticks. Hours are fetched one at a
  time with a pause and retries (the feed answers 503 now and then), kept in
  `<SYMBOL>/duka-hours/` until their month is written, so a stopped run
  carries on from the hour it reached.

Files are gd-core's `<store>/<SYMBOL>/<YYYY-MM-DD>.ticks` (GDTK v1) on the
broker's clock (New York + 7 hours). A file is written only for a whole day: a
weekend is an empty file; a weekday with no ticks or a long hole has none. What
was done is in `<store>/<SYMBOL>/import.json`. Run it again to carry on, and
with --top-up for the months published since.

  python tools/import_historical_ticks.py --out data/tick-archive --from 2009-01

Years of the Dukascopy markets into the real archive (stop any replay that
holds its lock first; about 650 hourly requests a month per market):

  python tools/import_historical_ticks.py --out C:/Users/Jordan/tick-archive \
      --symbols USDCHF,NZDUSD,EURGBP,AUDJPY,US30,UK100,JPN225 --from 2015-01

A few days only, e.g. to try a market (--from/--to as YYYY-MM-DD):

  python tools/import_historical_ticks.py --out <scratch> --symbols US30 \
      --from 2025-03-03 --to 2025-03-09
"""

from __future__ import annotations

import argparse
import datetime as dt
import http.client
import json
import lzma
import os
import re
import shutil
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile
from pathlib import Path

import numpy as np
import pandas as pd

DAY_MS = 86_400_000
HOUR_MS = 3_600_000
MAX_DAY_TICKS = 5_000_000  # gd-core refuses a day above this
AGENT = {"User-Agent": "Mozilla/5.0"}

# symbol: (HistData pair, digits, New York hour the week opens, longest hole in hours)
QUOTES = {
    "XAUUSD": ("XAUUSD", 2, 18, 3),
    "EURUSD": ("EURUSD", 5, 17, 3),
    "NAS100": ("NSXUSD", 1, 18, 3),
    "GBPUSD": ("GBPUSD", 5, 17, 3),
    "USDJPY": ("USDJPY", 3, 17, 3),
    "XAGUSD": ("XAGUSD", 3, 18, 3),
    "GBPJPY": ("GBPJPY", 3, 17, 3),
    "AUDUSD": ("AUDUSD", 5, 17, 3),
    "USDCAD": ("USDCAD", 5, 17, 3),
    "EURJPY": ("EURJPY", 3, 17, 3),
    "SPX500": ("SPXUSD", 1, 18, 3),
    "GER40": ("GRXEUR", 1, None, 14),
    "USOIL": ("WTIUSD", 3, 18, 3),
}
# symbol: (Binance pair, digits)
TRADES = {
    "BTCUSD": ("BTCUSDT", 2),
    "ETHUSD": ("ETHUSDT", 2),
    "SOLUSD": ("SOLUSDT", 2),
    "XRPUSD": ("XRPUSDT", 4),
}
# symbol: (Dukascopy name, digits of its integer prices, longest hole in hours).
# Digits checked against known prices on 11 Mar 2025 14:00 UTC (also
# USA500IDXUSD, USATECHIDXUSD and DEUIDXEUR: every index there is 3, FX 5, JPY 3).
DUKA = {
    "USDCHF": ("USDCHF", 5, 3),
    "NZDUSD": ("NZDUSD", 5, 3),
    "EURGBP": ("EURGBP", 5, 3),
    "AUDJPY": ("AUDJPY", 3, 3),
    "US30": ("USA30IDXUSD", 3, 3),
    "UK100": ("GBRIDXGBP", 3, 14),
    "JPN225": ("JPNIDXJPY", 3, 3),
}
DUKA_PAUSE = 0.3  # seconds between hourly requests
ALL = [*QUOTES, *TRADES, *DUKA]


class Missing(Exception):
    """The source does not have the month."""


def varints(values: np.ndarray) -> np.ndarray:
    """Every unsigned 64-bit value as a varint, joined."""
    v = values.astype(np.uint64)
    size = np.ones(len(v), dtype=np.int64)
    for k in range(1, 10):
        size += v >= (np.uint64(1) << np.uint64(7 * k))
    at = np.concatenate(([0], np.cumsum(size)))
    out = np.zeros(int(at[-1]), dtype=np.uint8)
    for k in range(int(size.max()) if len(size) else 0):
        has = size > k
        more = (size[has] > k + 1).astype(np.uint8) << 7
        out[at[:-1][has] + k] = ((v[has] >> np.uint64(7 * k)) & np.uint64(127)).astype(np.uint8) | more
    return out


def encode_day(ms: np.ndarray, bid: np.ndarray, ask: np.ndarray, digits: int) -> bytes:
    """GDTK v1, as gd-core's rules/ticks.rs writes it; bid and ask in points."""
    cols = np.empty((len(ms), 3), dtype=np.int64)
    for i, c in enumerate((ms, bid, ask - bid)):
        cols[:, i] = np.diff(c, prepend=0)
    flat = cols.reshape(-1)
    zig = ((flat << 1) ^ (flat >> 63)).astype(np.uint64)
    return b"GDTK" + bytes([1, digits]) + bytes(16) + varints(np.array([len(ms)])).tobytes() + varints(zig).tobytes()


def tidy(ms, bid, ask):
    """Oldest first, without quotes that changed nothing or are not quotes."""
    ok = (bid > 0) & (ask >= bid)
    order = np.argsort(ms[ok], kind="stable")
    ms, bid, ask = (c[ok][order] for c in (ms, bid, ask))
    keep = np.ones(len(ms), dtype=bool)
    keep[1:] = (np.diff(bid) != 0) | (np.diff(ask) != 0) | (np.diff(ms // HOUR_MS) != 0)
    return ms[keep], bid[keep], ask[keep]


def thin(ms, bid, ask):
    """First, lowest, highest and last tick of each 100 ms, for a day over the limit."""
    edges = np.flatnonzero(np.diff(ms // 100, prepend=-1))
    group = np.repeat(np.arange(len(edges)), np.diff(np.append(edges, len(ms))))
    order = np.lexsort((bid, group))
    ends = np.append(edges[1:], len(ms)) - 1
    keep = np.unique(np.concatenate((edges, ends, order[edges], order[ends])))
    return ms[keep], bid[keep], ask[keep]


def decode_day(blob: bytes):
    """A GDTK v1 day back to (ms, bid, ask) in points, and its digits."""
    if blob[:5] != b"GDTK\x01":
        raise ValueError("not a GDTK v1 day")
    raw = np.frombuffer(blob, dtype=np.uint8, offset=22)
    ends = np.flatnonzero(raw < 128)
    starts = np.concatenate(([0], ends[:-1] + 1))
    v = np.zeros(len(ends), dtype=np.uint64)
    for k in range(10):
        at = starts + k
        on = at <= ends
        if not on.any():
            break
        v[on] |= (raw[at[on]].astype(np.uint64) & np.uint64(127)) << np.uint64(7 * k)
    n = int(v[0]) if len(v) else 0
    z = v[1 : 1 + 3 * n]
    d = (z >> np.uint64(1)).astype(np.int64) ^ -(z & np.uint64(1)).astype(np.int64)
    c = np.cumsum(d.reshape(-1, 3), axis=0)
    return (c[:, 0], c[:, 1], c[:, 1] + c[:, 2]), blob[5]


# A spike: one to SPIKE_TICKS quotes that sit more than SPIKE_REL of the price
# away from the quotes on both sides of them, on the same side, while those two
# agree with each other, and that are gone again within SPIKE_MS. A move that
# holds (a weekend gap, news) is never one: the quote after it does not return.
SPIKE_REL = 0.005
SPIKE_TICKS = 3
SPIKE_MS = 60_000
# A day whose first quote is more than LEVEL_REL away from the last quote of
# the trading day before it is refused: the source changed what it quotes.
LEVEL_REL = 0.15


def spikes(ms, bid, ask, rel: float = SPIKE_REL, most: int = SPIKE_TICKS, within: int = SPIKE_MS) -> np.ndarray:
    """Which quotes are spikes (see SPIKE_REL), as a mask."""
    mid = (bid + ask).astype(np.float64)
    n = len(mid)
    bad = np.zeros(n, dtype=bool)
    for k in range(1, most + 1):
        if n < k + 2:
            break
        i = np.arange(1, n - k)
        before, after = mid[i - 1], mid[i + k]
        thr = rel * before
        up = np.ones(len(i), dtype=bool)
        down = np.ones(len(i), dtype=bool)
        for j in range(k):
            m = mid[i + j]
            up &= (m - before > thr) & (m - after > thr)
            down &= (before - m > thr) & (after - m > thr)
        hit = (up | down) & (np.abs(after - before) <= thr / 2) & (ms[i + k] - ms[i] <= within)
        for j in range(k):
            bad[i[hit] + j] = True
    return bad


def despike(ms, bid, ask):
    """The day without its spikes."""
    keep = ~spikes(ms, bid, ask)
    return ms[keep], bid[keep], ask[keep]


def level_break(before: float | None, ms, bid, ask, rel: float = LEVEL_REL) -> bool:
    """Whether a day opens more than `rel` away from the close `before` (a mid in points)."""
    if before is None or not len(ms):
        return False
    return abs((bid[0] + ask[0]) / 2 - before) > rel * before


def close_before(folder: Path, day: int, back: int = 10) -> float | None:
    """The last mid (in points) of the newest archived day with quotes before `day`."""
    for d in range(day - 1, day - 1 - back, -1):
        p = day_path(folder, d)
        if p.exists() and p.stat().st_size > 23:
            (_, bid, ask), _ = decode_day(p.read_bytes())
            if len(bid):
                return (bid[-1] + ask[-1]) / 2
    return None


def excluded(folder: Path, day: int) -> bool:
    """Whether `day` falls in a range `import.json` marks as wrong at the source
    ("excluded": {"YYYY-MM-DD:YYYY-MM-DD": reason}): never written again."""
    try:
        ranges = json.loads((folder / "import.json").read_text()).get("excluded", {})
    except (OSError, ValueError):
        return False
    date = str(dt.date(1970, 1, 1) + dt.timedelta(day))
    return any(a <= date <= b for a, b in (r.split(":") for r in ranges))


def finish_day(folder: Path, day: int, cut, digits: int, hole_h: int, always_open: bool, before: float | None):
    """Writes one broker day if it is whole, without spikes and without a level
    break. Returns (written, the day's last mid or `before`)."""
    if excluded(folder, day):
        return False, None  # the day after starts afresh: nothing to compare it with
    if not always_open:  # crypto trade prints bounce across a thin book: they are real
        cut = despike(*cut)
    if len(cut[0]) > MAX_DAY_TICKS:
        cut = thin(*cut)
    last = (cut[1][-1] + cut[2][-1]) / 2 if len(cut[0]) else before
    if level_break(before, *cut):
        print(f"{folder.name} {dt.date(1970, 1, 1) + dt.timedelta(day)}: opens over {LEVEL_REL:.0%} away from the day before: left out, check the source", flush=True)
        return False, before  # the next day is judged against the last good one, not this one
    if len(cut[0]) > MAX_DAY_TICKS or not whole(day, cut[0], hole_h, always_open):
        return False, last
    save(day_path(folder, day), encode_day(*cut, digits))
    return True, last


def parse_quotes(raw, digits: int):
    """HistData's `YYYYMMDD HHMMSSmmm,bid,ask,0`, on the broker's clock."""
    out = []
    scale = 10**digits
    for d in pd.read_csv(raw, header=None, usecols=[0, 1, 2], names=["t", "b", "a", "v"], dtype={"t": str}, chunksize=2_000_000):
        n = d.t.str.replace(" ", "").astype(np.int64).to_numpy()  # YYYYMMDDHHMMSSmmm
        days, where = np.unique(n // 10**9, return_inverse=True)
        base = np.array([(dt.date(x // 10000, x // 100 % 100, x % 100) - dt.date(1970, 1, 1)).days * DAY_MS for x in map(int, days)])
        c = n % 10**9
        ms = base[where] + (c // 10**7) * HOUR_MS + (c // 10**5 % 100) * 60_000 + c % 10**5 + 7 * HOUR_MS
        out.append((ms, np.rint(d.b.to_numpy() * scale).astype(np.int64), np.rint(d.a.to_numpy() * scale).astype(np.int64)))
    return tidy(*(np.concatenate(c) for c in zip(*out)))


def new_york_summer(sec: np.ndarray) -> np.ndarray:
    out = np.zeros(len(sec), dtype=bool)

    def at(year, month, nth, hour):  # the nth Sunday, at a UTC hour
        first = dt.date(year, month, 1)
        day = first + dt.timedelta((6 - first.weekday()) % 7 + 7 * (nth - 1))
        return (day - dt.date(1970, 1, 1)).days * 86_400 + hour * 3600

    if len(sec):
        years = [dt.datetime.fromtimestamp(int(s), dt.timezone.utc).year for s in (sec.min(), sec.max())]
        for y in range(years[0], years[1] + 1):
            out |= (sec >= at(y, 3, 2, 7)) & (sec < at(y, 11, 1, 6))
    return out


def parse_trades(raw, digits: int):
    """Binance aggTrades: price in column 1, UTC time in column 5 (microseconds from 2025)."""
    out = []
    scale = 10**digits
    for d in pd.read_csv(raw, header=None, usecols=[1, 5], names=list(range(8)), chunksize=2_000_000):
        ms = d[5].to_numpy().astype(np.int64)
        ms = np.where(ms > 10**14, ms // 1000, ms)
        ms = ms + np.where(new_york_summer(ms // 1000), 3, 2) * HOUR_MS
        price = np.rint(d[1].to_numpy().astype(float) * scale).astype(np.int64)
        out.append(tidy(ms, price, price))
    return tidy(*(np.concatenate(c) for c in zip(*out)))


def check_clock(ms: np.ndarray, hour: int | None) -> None:
    """The middle of the month's week opens must be at the market's New York hour
    (a thin market's first tick of one week can be late, or a stray one early)."""
    starts = ms[1:][np.diff(ms) > 30 * HOUR_MS] - 7 * HOUR_MS
    if hour is not None and len(starts):
        opens = float(np.median(starts % DAY_MS)) / HOUR_MS
        if abs(opens - hour) > 0.6:
            raise ValueError(f"the week opens at {opens:.2f}, not {hour}:00 New York: its clock is not known")


def whole(day: int, ms: np.ndarray, hole_h: int, always_open: bool) -> bool:
    """Whether the ticks of broker day `day` (days since 1970) cover it."""
    if (day + 3) % 7 >= 5 and not always_open:
        return True
    edges = np.concatenate(([day * DAY_MS], ms, [(day + 1) * DAY_MS]))
    return int(np.diff(edges).max()) <= hole_h * HOUR_MS


def day_path(folder: Path, day: int) -> Path:
    return folder / f"{dt.date(1970, 1, 1) + dt.timedelta(day)}.ticks"


def save(path: Path, data: bytes) -> None:
    part = path.with_suffix(".part")
    part.write_bytes(data)
    os.replace(part, path)


def write_month(folder: Path, digits: int, hole_h: int, always_open: bool, first: int, last: int, data):
    """Writes broker days [first, last]. The two ends of a source month each hold
    only part of their day: those wait in `edges` for the month next to it."""
    ms, bid, ask = data
    edge_files = folder / "edges"
    written = skipped = 0
    before = None
    for day in range(first, last + 1):
        a, b = np.searchsorted(ms, [day * DAY_MS, (day + 1) * DAY_MS])
        cut = (ms[a:b], bid[a:b], ask[a:b])
        if day in (first, last):
            mine, theirs = ("after", "before") if day == first else ("before", "after")
            other = edge_files / f"{day}.{theirs}.npz"
            edge_files.mkdir(exist_ok=True)
            np.savez(edge_files / f"{day}.{mine}.npz", *cut)
            if not other.exists():
                continue
            with np.load(other) as o:
                cut = tidy(*(np.concatenate((c, o[k])) for c, k in zip(cut, o.files)))
        if before is None:
            before = close_before(folder, day)
        ok, before = finish_day(folder, day, cut, digits, hole_h, always_open, before)
        written += ok
        skipped += not ok
    return written, skipped


def get(url: str, data: bytes | None = None, headers: dict | None = None, to: Path | None = None, timeout: float = 120) -> bytes:
    with urllib.request.urlopen(urllib.request.Request(url, data=data, headers={**AGENT, **(headers or {})}), timeout=timeout) as r:
        if to is None:
            return r.read()
        with to.open("wb") as f:
            shutil.copyfileobj(r, f, 1 << 20)
        return b""


def fetch(symbol: str, year: int, month: int, to: Path) -> None:
    """The source's zip of the month. Raises Missing when it has none."""
    if symbol in TRADES:
        pair = TRADES[symbol][0]
        try:
            get(f"https://data.binance.vision/data/spot/monthly/aggTrades/{pair}/{pair}-aggTrades-{year}-{month:02}.zip", to=to)
        except urllib.error.HTTPError as e:
            if e.code == 404:
                raise Missing from e
            raise
        return
    pair = QUOTES[symbol][0]
    base = f"https://www.histdata.com/download-free-forex-historical-data/?/ascii/tick-data-quotes/{pair.lower()}/{year}/{month}"
    page = get(base).decode("utf-8", "replace")
    fields = dict(re.findall(r'name="(tk|date|datemonth|platform|timeframe|fxpair)" id="\w+" value="([^"]*)"', page))
    if "file_down" not in page:
        raise ValueError("no download on the page")
    if not fields.get("tk") or fields.get("datemonth") != f"{year}{month:02}":
        raise Missing
    get("https://www.histdata.com/get.php", urllib.parse.urlencode(fields).encode(), {"Referer": base}, to)
    if not zipfile.is_zipfile(to):
        raise ValueError(f"the answer is not a zip ({to.stat().st_size} bytes)")


def duka_hour(name: str, hour: int, cache: Path) -> np.ndarray:
    """One UTC hour (hours since 1970) as rows of (UTC ms, bid, ask) in points."""
    path = cache / f"{hour}.npy"
    if path.exists():
        return np.load(path)
    t = dt.datetime.fromtimestamp(hour * 3600, dt.timezone.utc)
    url = f"https://datafeed.dukascopy.com/datafeed/{name}/{t.year}/{t.month - 1:02}/{t.day:02}/{t.hour:02}h_ticks.bi5"
    for attempt in range(12):
        try:
            raw = get(url, timeout=40)
            break
        except urllib.error.HTTPError as e:
            if e.code == 404:  # nothing published for the hour
                raw = b""
                break
            err = e
        except (OSError, http.client.HTTPException) as e:
            err = e
        time.sleep(min(60, 2 ** (attempt + 1)))
    else:
        raise ConnectionError(f"{url}: {err}")
    time.sleep(DUKA_PAUSE)
    body = lzma.decompress(raw) if raw else b""
    rec = np.frombuffer(body, dtype=">u4", count=len(body) // 20 * 5).reshape(-1, 5)
    rows = np.empty((len(rec), 3), dtype=np.int64)
    rows[:, 0] = hour * HOUR_MS + rec[:, 0].astype(np.int64)
    rows[:, 1] = rec[:, 2]  # bid
    rows[:, 2] = rec[:, 1]  # ask
    cache.mkdir(parents=True, exist_ok=True)
    part = path.with_suffix(".part")
    with part.open("wb") as f:
        np.save(f, rows)
    os.replace(part, path)
    return rows


def import_duka(store: Path, symbol: str, first: int, last: int) -> dict:
    """Broker days [first, last] (days since 1970) from Dukascopy's UTC hours."""
    name, digits, hole = DUKA[symbol]
    folder = store / symbol
    cache = folder / "duka-hours"
    folder.mkdir(parents=True, exist_ok=True)
    # A broker day starts 2 or 3 hours before its UTC day.
    hours = range((first * DAY_MS - 3 * HOUR_MS) // HOUR_MS, ((last + 1) * DAY_MS - 2 * HOUR_MS) // HOUR_MS)
    # Saturday (UTC) is closed for every market here: never asked for.
    rows = [duka_hour(name, h, cache) for h in hours if (h // 24 + 3) % 7 != 5]
    rows = np.concatenate(rows) if rows else np.zeros((0, 3), dtype=np.int64)
    utc = rows[:, 0]
    ms = utc + np.where(new_york_summer(utc // 1000), 3, 2) * HOUR_MS
    ms, bid, ask = tidy(ms, rows[:, 1], rows[:, 2])
    written = skipped = 0
    before = close_before(folder, first)
    for day in range(first, last + 1):
        a, b = np.searchsorted(ms, [day * DAY_MS, (day + 1) * DAY_MS])
        ok, before = finish_day(folder, day, (ms[a:b], bid[a:b], ask[a:b]), digits, hole, False, before)
        written += ok
        skipped += not ok
    for h in hours:  # this range's hours only: another run may hold others
        (cache / f"{h}.npy").unlink(missing_ok=True)
    return {"ticks": int(len(ms)), "days": written, "left_out": skipped}


def import_month(store: Path, symbol: str, year: int, month: int) -> dict:
    folder = store / symbol
    folder.mkdir(parents=True, exist_ok=True)
    if symbol in DUKA:
        start = (dt.date(year, month, 1) - dt.date(1970, 1, 1)).days
        end = (dt.date(year + month // 12, month % 12 + 1, 1) - dt.date(1970, 1, 1)).days
        return import_duka(store, symbol, start, end - 1)
    zipped = folder / "download.zip"
    try:
        fetch(symbol, year, month, zipped)
        with zipfile.ZipFile(zipped) as z:
            name = next(n for n in z.namelist() if n.endswith(".csv"))
            with z.open(name) as raw:
                if symbol in TRADES:
                    _, digits = TRADES[symbol]
                    data, hole, hour = parse_trades(raw, digits), 3, None
                else:
                    _, digits, hour, hole = QUOTES[symbol]
                    data = parse_quotes(raw, digits)
    finally:
        zipped.unlink(missing_ok=True)
    check_clock(data[0], hour)
    # The broker's clock is ahead of the source's, so a source month reaches from
    # inside its first broker day into the first one of the next month.
    start = (dt.date(year, month, 1) - dt.date(1970, 1, 1)).days
    end = (dt.date(year + month // 12, month % 12 + 1, 1) - dt.date(1970, 1, 1)).days
    written, skipped = write_month(folder, digits, hole, symbol in TRADES, start, end, data)
    return {"ticks": int(len(data[0])), "days": written, "left_out": skipped}


def run(store: Path, symbols: list[str], first: str, last: str, free_gb: float, pause: float) -> int:
    store.mkdir(parents=True, exist_ok=True)
    y, m = map(int, last.split("-"))
    failed = 0
    while f"{y}-{m:02}" >= first:
        key = f"{y}-{m:02}"
        for symbol in symbols:
            log = store / symbol / "import.json"
            done = json.loads(log.read_text()) if log.exists() else {}
            if key in done.get("months", {}) or key <= done.get("starts_after", ""):
                continue
            if shutil.disk_usage(store).free < free_gb * 1e9:
                print(f"stopped: less than {free_gb:g} GB free", flush=True)
                return 2
            try:
                got = import_month(store, symbol, y, m)
            except Missing:
                # Older than everything held: the market's history starts after it.
                if done.get("months") and key < min(done["months"]):
                    done["starts_after"] = key
                    save(log, json.dumps(done, indent=1).encode())
                print(f"{symbol} {key}: not at the source", flush=True)
                time.sleep(pause)
                continue
            except Exception as e:  # one month's failure: the next run tries it again
                print(f"{symbol} {key}: {type(e).__name__}: {e}", flush=True)
                failed += 1
                time.sleep(pause * 5)
                continue
            done.setdefault("source", f"Binance {TRADES[symbol][0]} trades (price only, no spread)" if symbol in TRADES else f"Dukascopy {DUKA[symbol][0]} quotes" if symbol in DUKA else "HistData quotes")
            done.setdefault("months", {})[key] = got
            save(log, json.dumps(done, indent=1).encode())
            print(f"{symbol} {key}: {got}", flush=True)
            time.sleep(pause)
        y, m = (y, m - 1) if m > 1 else (y - 1, 12)
    return 1 if failed else 0


def main() -> int:
    newest = dt.date.today().replace(day=1) - dt.timedelta(1)
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--symbols", default="ALL")
    ap.add_argument("--from", dest="first", default="2009-01", help="oldest month")
    ap.add_argument("--to", dest="last", default=f"{newest:%Y-%m}", help="newest month (the last whole one)")
    ap.add_argument("--free-gb", type=float, default=20, help="stop when less than this is free")
    ap.add_argument("--pause", type=float, default=6, help="seconds between downloads")
    ap.add_argument("--top-up", action="store_true", help="only the last three months")
    a = ap.parse_args()
    symbols = ALL if a.symbols.upper() == "ALL" else [s.strip().upper() for s in a.symbols.split(",")]
    if unknown := [s for s in symbols if s not in ALL]:
        ap.error(f"no real tick source for {', '.join(unknown)}")
    if len(a.first) == 10:  # days: Dukascopy markets only, logged under "days"
        if bad := [s for s in symbols if s not in DUKA]:
            ap.error(f"days are for Dukascopy markets only, not {', '.join(bad)}")
        epoch = dt.date(1970, 1, 1)
        lo, hi = ((dt.date.fromisoformat(x) - epoch).days for x in (a.first, a.last))
        for symbol in symbols:
            got = import_duka(a.out, symbol, lo, hi)
            log = a.out / symbol / "import.json"
            done = json.loads(log.read_text()) if log.exists() else {}
            done.setdefault("source", f"Dukascopy {DUKA[symbol][0]} quotes")
            done.setdefault("days", {})[f"{a.first}:{a.last}"] = got
            save(log, json.dumps(done, indent=1).encode())
            print(f"{symbol} {a.first}..{a.last}: {got}", flush=True)
        return 0
    first = max(a.first, f"{newest - dt.timedelta(62):%Y-%m}") if a.top_up else a.first
    return run(a.out, symbols, first, a.last, a.free_gb, a.pause)


if __name__ == "__main__":
    sys.exit(main())
