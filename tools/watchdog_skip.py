"""Tell this PC's watchdog to leave a piece alone because it now runs elsewhere.

    python tools/watchdog_skip.py engine     # adds engine to WATCHDOG_SKIP in harness.env

A moved piece restarted here would run twice: two desks, or two Telegram
clients on one session (which Telegram can revoke).
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def add(piece: str, env: Path = ROOT / "harness.env") -> set[str]:
    lines = env.read_text(encoding="utf-8").splitlines()
    out, pieces, found = [], {piece}, False
    for line in lines:
        m = re.match(r"\s*WATCHDOG_SKIP\s*=(.*)", line)
        if m:
            found = True
            pieces |= {x.strip() for x in m.group(1).split(",") if x.strip()}
            line = "WATCHDOG_SKIP=" + ",".join(sorted(pieces))
        out.append(line)
    if not found:
        out += ["", "# Pieces moved to the OVH server: this PC's watchdog leaves them alone.",
                "WATCHDOG_SKIP=" + ",".join(sorted(pieces))]
    env.write_text("\n".join(out) + "\n", encoding="utf-8")
    return pieces


if __name__ == "__main__":
    print("WATCHDOG_SKIP=" + ",".join(sorted(add(sys.argv[1]))))
