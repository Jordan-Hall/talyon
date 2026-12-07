"""Record the desk's link and price freshness every few seconds, read-only.

    python tools/desk_live_soak.py [--hours 6] [--every 10] [--out data/audit/desk-live-soak.jsonl]
    python tools/desk_live_soak.py --report data/audit/desk-live-soak.jsonl

Each row: time, the engine's transport and whether it is up, armed, open
positions/orders, and each quote's age. The report gives link-down time,
price-age percentiles per symbol and the longest stale stretch.
"""

from __future__ import annotations

import argparse
import json
import re
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DESK = "http://100.98.173.83:8791"


def token() -> str:
    for line in (ROOT / "harness.env").read_text(encoding="utf-8").splitlines():
        m = re.match(r"\s*CORE_TOKEN\s*=(.*)", line)
        if m:
            return m.group(1).strip().strip('"')
    raise SystemExit("CORE_TOKEN not in harness.env")


def sample(tok: str) -> dict:
    now = int(time.time() * 1000)
    try:
        req = urllib.request.Request(DESK + "/state", headers={"Authorization": f"Bearer {tok}"})
        with urllib.request.urlopen(req, timeout=5) as r:
            s = json.load(r)
    except Exception as e:  # noqa: BLE001 - an unanswered desk is a data point
        return {"at_ms": now, "error": type(e).__name__}
    eng = s.get("engine") or {}
    quotes = {k: now - int(v.get("time_ms") or 0) for k, v in (s.get("quotes") or {}).items()}
    return {"at_ms": now, "transport": eng.get("transport"), "up": eng.get("transport_up"), "armed": eng.get("armed"),
            "positions": len(s.get("positions") or []), "orders": len(s.get("orders") or []), "quote_age_ms": quotes}


def record(hours: float, every: float, out: Path) -> None:
    tok = token()
    end = time.time() + hours * 3600
    out.parent.mkdir(parents=True, exist_ok=True)
    while time.time() < end:
        row = sample(tok)
        with out.open("a", encoding="utf-8") as f:
            f.write(json.dumps(row) + "\n")
        time.sleep(every)


def pct(v: list[float], p: float) -> float:
    v = sorted(v)
    return v[min(len(v) - 1, int(p / 100 * len(v)))] if v else float("nan")


def report(path: Path) -> None:
    rows = [json.loads(l) for l in path.read_text(encoding="utf-8").splitlines() if l.strip()]
    if not rows:
        print("no samples")
        return
    span_h = (rows[-1]["at_ms"] - rows[0]["at_ms"]) / 3_600_000
    down = [r for r in rows if r.get("error") or not r.get("up")]
    print(f"{len(rows)} samples over {span_h:.1f} h; transport {sorted({r.get('transport') for r in rows if r.get('transport')})}")
    print(f"link down or desk unanswered: {len(down)} samples")
    symbols = sorted({k for r in rows for k in (r.get('quote_age_ms') or {})})
    for sym in symbols:
        ages = [r["quote_age_ms"][sym] / 1000 for r in rows if sym in (r.get("quote_age_ms") or {})]
        run = longest = 0
        for a in ages:
            run = run + 1 if a > 60 else 0
            longest = max(longest, run)
        print(f"  {sym:8} price age p50 {pct(ages, 50):5.1f}s p90 {pct(ages, 90):5.1f}s p99 {pct(ages, 99):6.1f}s max {max(ages):7.1f}s | longest >60s stretch {longest} samples")


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--hours", type=float, default=6)
    ap.add_argument("--every", type=float, default=10)
    ap.add_argument("--out", default=str(ROOT / "data" / "audit" / "desk-live-soak.jsonl"))
    ap.add_argument("--report")
    a = ap.parse_args()
    if a.report:
        report(Path(a.report))
    else:
        record(a.hours, a.every, Path(a.out))
