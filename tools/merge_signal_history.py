"""Join each channel's Telegram export with what the desk has received since.

The export stops on the day it was taken. The desk's ledger journals every
message the watcher delivers, with each edit as a new revision, so it carries
the history on to today without a second Telegram login beside the live
watcher. A message in both keeps the export's copy.

Each ledger message is written once, at the time it was first posted, with its
last revision's text. That is the same shape the export has (Telegram exports
the edited text under the original date), so the replay reads both the same way.

    python tools/merge_signal_history.py data/signals state/gd-core/ledger.db data/signals-merged
"""

from __future__ import annotations

import json
import pathlib
import sqlite3
import sys
from datetime import datetime, timezone


def main() -> int:
    exports = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "data/signals")
    ledger = pathlib.Path(sys.argv[2] if len(sys.argv) > 2 else "state/gd-core/ledger.db")
    out = pathlib.Path(sys.argv[3] if len(sys.argv) > 3 else "data/signals-merged")
    out.mkdir(parents=True, exist_ok=True)

    db = sqlite3.connect(f"file:{ledger.as_posix()}?mode=ro", uri=True)
    latest: dict[tuple[int, int], dict] = {}
    for (payload,) in db.execute("SELECT payload FROM signal_journal ORDER BY received_ms"):
        try:
            p = json.loads(payload)
        except (TypeError, ValueError):
            continue
        latest[(int(p["channel_id"]), int(p["message_id"]))] = p

    for path in sorted(exports.glob("*.jsonl")):
        rows = [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line.strip()]
        if not rows:
            continue
        channel_id = int(rows[0]["channel_id"])
        have = {int(r["id"]) for r in rows}
        added = 0
        for (cid, mid), p in sorted(latest.items(), key=lambda kv: kv[1]["at_ms"]):
            if cid != channel_id or mid in have or not str(p.get("text") or "").strip():
                continue
            rows.append({
                "channel_id": cid,
                "channel": p.get("channel") or rows[0]["channel"],
                "id": mid,
                "date": datetime.fromtimestamp(p["at_ms"] / 1000, timezone.utc).isoformat(),
                "edit_date": None,
                "reply_to": p.get("reply_to"),
                "text": p["text"],
                "voice": bool(p.get("voice")),
                "source": "ledger",
            })
            added += 1
        rows.sort(key=lambda r: r["date"])
        with (out / path.name).open("w", encoding="utf-8") as fh:
            for r in rows:
                fh.write(json.dumps(r, ensure_ascii=False) + "\n")
        print(f"{rows[0]['channel']}: {len(rows) - added} exported + {added} from the ledger, to {rows[-1]['date'][:16]}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
