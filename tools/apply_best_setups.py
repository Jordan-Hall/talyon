"""Set each signal channel to the best setup a gd-config-fit run found for it.

    python tools/apply_best_setups.py data/review/2026-09-25/config-fit.txt [--apply]

Reads the "best all" line of each channel in the walk-forward section (the
setting with the best result over the whole history), translates its name into
the channel's settings exactly as gd-config-fit applied it, and prints the
changes. With --apply it writes them to the desk through PUT /settings and
saves the before and after under data/audit/, so any channel can be put back.
A channel whose best setup took no trades keeps what it has. Each channel's
mode (auto, notify, off) is left alone.
"""

from __future__ import annotations

import json
import re
import sys
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DESK = "http://100.98.173.83:8791"


def token() -> str:
    for line in (ROOT / "harness.env").read_text(encoding="utf-8").splitlines():
        if line.startswith("CORE_TOKEN="):
            return line.split("=", 1)[1].strip().strip('"')
    raise SystemExit("CORE_TOKEN not in harness.env")


def best_setups(report: Path) -> dict[str, tuple[str, int]]:
    """Channel name -> (setup name, trades) from the walk-forward section."""
    text = report.read_text(encoding="utf-8")
    section = text.split("== walk-forward, each channel choosing its own", 1)[1]
    out, channel = {}, None
    for line in section.splitlines():
        if line.startswith("    "):
            m = re.match(r"\s+best all\s+(\d+) trades .*\((.+)\)\s*$", line)
            if m and channel:
                out[channel] = (m.group(2), int(m.group(1)))
        elif line.startswith("  ") and not line.strip().startswith(("every channel",)):
            channel = line.strip()
    return out


def settings_for(name: str) -> dict:
    """The channel settings a gd-config-fit setup name stands for."""
    parts = name.split()
    s: dict = {"exit": {"bank_total_pips": None, "stagger_targets": False},
               "entry_offset_pips": 0.0, "offset_moves_stop": False, "layer_weights": []}
    s["require_stated_stop"] = parts[0] == "needs-sl"
    m = re.fullmatch(r"layers(\d+)", parts[1])
    if not m:
        raise ValueError(f"layering not handled: {parts[1]}")
    s["range_layers"] = s["max_layers"] = int(m.group(1))
    s["exit"]["broker_target"] = 0 if parts[2] == "no-tp" else int(parts[2][2:])
    s["exit"]["lock_at_first_pips"] = None if parts[3] == "nolock" else float(parts[3][4:])
    s["exit"]["ladder"] = parts[4] == "ladder"
    manage = parts[5]
    if manage == "be-off":
        s.update(breakeven_at_pips=1e9, breakeven_at_r=0.0)
    elif m := re.fullmatch(r"be(\d+)total-hold", manage):
        s.update(breakeven_at_pips=float(m.group(1)), breakeven_at_r=0.0, breakeven_on_total=True, after_breakeven="hold")
    elif m := re.fullmatch(r"be(\d+)-hold", manage):
        s.update(breakeven_at_pips=float(m.group(1)), breakeven_at_r=0.0, after_breakeven="hold")
    elif m := re.fullmatch(r"be(\d+)-trail(\d+)", manage):
        s.update(breakeven_at_pips=float(m.group(1)), breakeven_at_r=0.0, after_breakeven="trail",
                 trail_pips=float(m.group(2)), trail_r=0.0)
    else:
        raise ValueError(f"management not handled: {manage}")
    if len(parts) > 6:
        raise ValueError(f"extras not handled: {parts[6:]}")
    return s


def call(method: str, path: str, body: dict | None = None) -> dict:
    req = urllib.request.Request(DESK + path, method=method, headers={"Authorization": f"Bearer {token()}",
                                                                       "Content-Type": "application/json"},
                                 data=json.dumps(body).encode() if body is not None else None)
    with urllib.request.urlopen(req, timeout=30) as r:
        raw = r.read()
    return json.loads(raw) if raw else {}


def main() -> int:
    report = Path(sys.argv[1])
    best = best_setups(report)
    current = call("GET", "/settings")
    before = json.loads(json.dumps(current))
    for ch in current["signal_channels"]:
        found = best.get(ch["name"])
        if not found:
            print(f"{ch['name']}: not in the report, unchanged")
            continue
        name, trades = found
        if trades == 0:
            print(f"{ch['name']}: best setup took no trades, unchanged")
            continue
        patch = settings_for(name)
        exit_ = {**ch.get("exit", {}), **patch.pop("exit")}
        ch.update(patch)
        ch["exit"] = exit_
        print(f"{ch['name']}: {name} ({trades} trades)")
    if "--apply" in sys.argv:
        stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
        (ROOT / "data" / "audit" / f"settings-before-best-{stamp}.json").write_text(json.dumps(before, indent=1))
        call("PUT", "/settings", current)
        (ROOT / "data" / "audit" / f"settings-after-best-{stamp}.json").write_text(json.dumps(call("GET", "/settings"), indent=1))
        print(f"applied; before/after saved as data/audit/settings-*-best-{stamp}.json")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
