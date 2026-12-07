"""The desk container's health check: up, connected, and prices fresh.

"Connected" alone is not enough: on 28 September the native link read up
while its prices were 78 minutes old. While gold trades (Sunday 22:00 to
Friday 21:00 UTC, bar the daily hour from 21:00), gold's last price must be
under two minutes old.
"""

import json
import os
import sys
import time
import urllib.request
from datetime import datetime, timezone


def gold_open(now: datetime) -> bool:
    wd, h = now.weekday(), now.hour
    if wd == 5 or (wd == 6 and h < 22) or (wd == 4 and h >= 21):
        return False
    return h != 21


def main() -> int:
    token = os.environ.get("CORE_TOKEN", "")
    req = urllib.request.Request("http://127.0.0.1:8791/state", headers={"Authorization": f"Bearer {token}"})
    try:
        with urllib.request.urlopen(req, timeout=5) as r:
            state = json.load(r)
    except Exception as e:  # noqa: BLE001
        print(f"unanswered: {type(e).__name__}")
        return 1
    if not (state.get("engine") or {}).get("transport_up"):
        print("broker link down")
        return 1
    now = datetime.now(timezone.utc)
    gold = (state.get("quotes") or {}).get("XAUUSD") or {}
    age = time.time() - (gold.get("time_ms") or 0) / 1000
    if gold_open(now) and age > 120:
        print(f"gold price {age:.0f} s old while the market is open")
        return 1
    print("ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
