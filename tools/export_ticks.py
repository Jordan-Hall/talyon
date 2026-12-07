"""Gold (or any symbol's) ticks from the desk's MT5 terminal on this PC, as the
replay tools read them: time_msc_utc,bid,ask,last,volume,flags.

    python tools/export_ticks.py XAUUSD 2026-09-25 data/xauusd_ticks_sep25_now.csv [--terminal PATH] [--check data/xauusd_ticks_sep24_25.csv]

Read only: it attaches to the running terminal and never trades. The broker
quotes in its own clock; the offset to UTC comes from the freshest quote
(src/broker_clock.py). --check compares the overlap with an earlier file and
refuses to write if the prices do not line up there.
"""

from __future__ import annotations

import bisect
import csv
import sys
from datetime import datetime, timezone
from pathlib import Path

import MetaTrader5 as mt5

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from src.broker_clock import detect_server_offset_seconds  # noqa: E402

DEFAULT_TERMINAL = r"C:\Users\Jordan\Desktop\mt5-gold-desk\terminal64.exe"


def main(argv: list[str]) -> int:
    symbol, start, out = argv[0], argv[1], Path(argv[2])
    terminal = argv[argv.index("--terminal") + 1] if "--terminal" in argv else DEFAULT_TERMINAL
    check = Path(argv[argv.index("--check") + 1]) if "--check" in argv else None
    if not mt5.initialize(path=terminal):
        raise SystemExit(f"could not attach to {terminal}: {mt5.last_error()}")
    try:
        offset = detect_server_offset_seconds(mt5, [symbol])
        begin = datetime.fromisoformat(start).replace(tzinfo=timezone.utc).timestamp() + offset
        end = datetime.now(timezone.utc).timestamp() + offset + 3600
        rows, cursor = [], begin
        # A day at a time: one call for weeks of ticks runs out of memory in the terminal.
        while cursor < end:
            ticks = mt5.copy_ticks_range(symbol, datetime.fromtimestamp(cursor, timezone.utc),
                                         datetime.fromtimestamp(min(cursor + 86400, end), timezone.utc), mt5.COPY_TICKS_ALL)
            if ticks is None:
                raise SystemExit(f"copy_ticks_range failed: {mt5.last_error()}")
            rows.extend((int(t["time_msc"]) - offset * 1000, float(t["bid"]), float(t["ask"]), float(t["last"]),
                         int(t["volume"]), int(t["flags"])) for t in ticks)
            cursor += 86400
    finally:
        mt5.shutdown()
    rows = sorted({r[0]: r for r in rows}.values())
    if not rows:
        raise SystemExit("no ticks")
    if check:
        with check.open(encoding="utf-8") as f:
            old = [(int(r[0]), float(r[1])) for r in list(csv.reader(f))[1:]]
        times = [t for t, _ in old]
        diffs = []
        for ms, bid, *_ in rows[:: max(1, len(rows) // 5000)]:
            i = bisect.bisect_left(times, ms)
            if i < len(times) and times[i] == ms:
                diffs.append(abs(old[i][1] - bid))
        if len(diffs) < 50 or sorted(diffs)[len(diffs) // 2] > 0.05:
            raise SystemExit(f"the overlap with {check} does not line up ({len(diffs)} matching times); nothing written")
        print(f"overlap with {check}: {len(diffs)} matching times, median bid difference {sorted(diffs)[len(diffs) // 2]:.3f}")
    with out.open("w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["time_msc_utc", "bid", "ask", "last", "volume", "flags"])
        for ms, bid, ask, last, vol, flags in rows:
            w.writerow([ms, f"{bid:.5f}", f"{ask:.5f}", f"{last:.5f}", vol, flags])
    first = datetime.fromtimestamp(rows[0][0] / 1000, timezone.utc)
    last = datetime.fromtimestamp(rows[-1][0] / 1000, timezone.utc)
    print(f"{len(rows)} ticks {first:%Y-%m-%d %H:%M} to {last:%Y-%m-%d %H:%M} UTC, broker offset {offset // 3600}h -> {out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
