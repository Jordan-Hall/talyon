"""Pull price history from the bridge, for the backtest to replay against.

A signal is only worth what price did next, so the backtest needs the bars that
cover the channel exports — minute bars, because a scalp that hits its stop and
its target inside the same five minutes has to be resolved in the order it
happened, and only minutes come close to telling us that.

    python tools/fetch_bars.py --symbol XAUUSD --from 2026-06-01 --out data/bars

It writes one CSV per symbol: time,open,high,low,close. Re-running extends the
file rather than refetching it, because MT5 hands these over slowly.
"""

from __future__ import annotations

import argparse
import csv
import datetime as dt
import json
import pathlib
import sys
import time
import urllib.parse
import urllib.request

CHUNK_SECONDS = 6 * 3600  # a chunk small enough to stay under the 5000-bar cap


def token(env_path: pathlib.Path) -> str:
    for line in env_path.read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("BRIDGE_TOKEN="):
            return line.split("=", 1)[1].strip().strip("\"'")
    return ""


def fetch(base: str, tok: str, symbol: str, tf: str, start: int, end: int) -> list[dict]:
    q = urllib.parse.urlencode({"symbol": symbol, "tf": tf, "start": start, "end": end})
    req = urllib.request.Request(f"{base}/bars?{q}")
    if tok:
        req.add_header("authorization", f"Bearer {tok}")
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.loads(r.read())


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--symbol", default="XAUUSD")
    ap.add_argument("--tf", default="M1")
    ap.add_argument("--from", dest="start", default="2026-06-01")
    ap.add_argument("--to", dest="end", default="")
    ap.add_argument("--base", default="http://100.98.173.83:8702")
    ap.add_argument("--env", default="harness.env")
    ap.add_argument("--out", default="data/bars")
    args = ap.parse_args()

    tok = token(pathlib.Path(args.env))
    out_dir = pathlib.Path(args.out)
    out_dir.mkdir(parents=True, exist_ok=True)
    path = out_dir / f"{args.symbol}_{args.tf}.csv"

    start = int(dt.datetime.fromisoformat(args.start).replace(tzinfo=dt.timezone.utc).timestamp())
    end = int(
        dt.datetime.fromisoformat(args.end).replace(tzinfo=dt.timezone.utc).timestamp()
        if args.end
        else time.time()
    )

    # Carry on from where the file stops, so a second run is cheap.
    seen: set[int] = set()
    if path.exists():
        with path.open(encoding="utf-8") as fh:
            for row in csv.DictReader(fh):
                seen.add(int(row["time"]))
        if seen:
            # The whole range is still walked — the gap may be *before* what is
            # already here, and resuming from the newest bar would skip it
            # silently. Duplicates are dropped as they arrive instead.
            print(f"{path} already holds {len(seen)} bars; filling the gaps")

    new = 0
    with path.open("a", newline="", encoding="utf-8") as fh:
        w = csv.writer(fh)
        if not seen:
            w.writerow(["time", "open", "high", "low", "close"])
        at = start
        while at < end:
            chunk_end = min(at + CHUNK_SECONDS, end)
            try:
                bars = fetch(args.base, tok, args.symbol, args.tf, at, chunk_end)
            except Exception as e:  # noqa: BLE001 - one bad chunk must not lose the rest
                print(f"! {dt.datetime.utcfromtimestamp(at):%Y-%m-%d %H:%M}: {e}", flush=True)
                at = chunk_end
                continue
            for b in bars:
                t = int(b.get("time", 0))
                if t and t not in seen:
                    seen.add(t)
                    w.writerow([t, b["open"], b["high"], b["low"], b["close"]])
                    new += 1
            fh.flush()
            if new and new % 20_000 < len(bars):
                print(f"  {dt.datetime.utcfromtimestamp(at):%Y-%m-%d} … {new} bars", flush=True)
            at = chunk_end
    print(f"{new} new bars -> {path} ({len(seen)} total)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
