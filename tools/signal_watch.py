"""Signal watcher: flag signals that looked tradeable but were not traded.

Watches the engine's signal journal and raises an issue whenever a message that
carries the shape of a real order — a direction, a price and a stop or target —
is dropped (NotASignal / NothingToManage / Ignored) or fails at the broker. That
is exactly the failure class that hid for a day: a fresh entry read as
management because a disclaimer said "be", so it was silently skipped. A watcher
sees it the moment it happens instead of on a screenshot hours later.

Run it beside the desk:

    python -m tools.signal_watch                      # print + log, poll every 20s
    SIGNAL_WATCH_WEBHOOK=https://... python -m tools.signal_watch   # also POST each issue

It is read-only against the ledger (opened read-only) and never touches a trade.
Each issue is emitted once: the last journal row id it has reported is kept in
state/signal_watch.cursor so a restart does not replay the backlog.
"""
from __future__ import annotations

import json
import os
import re
import sqlite3
import sys
import time
import urllib.request
from datetime import datetime, timezone, timedelta
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LEDGER = ROOT / "state" / "gd-core" / "ledger.db"
LOG = ROOT / "logs" / "signal_watch.log"
CURSOR = ROOT / "state" / "signal_watch.cursor"
WEBHOOK = os.getenv("SIGNAL_WATCH_WEBHOOK", "").strip()
POLL_SECONDS = int(os.getenv("SIGNAL_WATCH_POLL_SECONDS", "20"))
LOCAL_TZ = timezone(timedelta(hours=int(os.getenv("SIGNAL_WATCH_TZ_HOURS", "1"))))  # BST by default

DIRECTION = re.compile(r"\b(buy|sell|long|short)\b", re.I)
PRICE = re.compile(r"\b\d{3,6}(?:\.\d+)?\b")
PLAN_WORD = re.compile(r"\b(sl|tp|stop|target|entry|area|tp1)\b", re.I)

# Outcomes that mean "the desk did not open the trade". "placed" and "managed"
# are healthy; everything here is a signal that produced no new position.
DROPPED = {"ignored", "failed"}
# Ignore reasons that are genuinely not signals, so the watcher does not cry
# wolf over greetings and announcements even though they may contain a number.
BENIGN_REASONS = {"AlreadySeen", "ChannelOff", "NotFollowingManagement", "TooManyOpen"}


def looks_tradeable(text: str) -> bool:
    return bool(DIRECTION.search(text) and PRICE.search(text) and PLAN_WORD.search(text))


def when(ms: int) -> str:
    return datetime.fromtimestamp(ms / 1000, LOCAL_TZ).strftime("%d %b %H:%M:%S")


def read_cursor() -> int:
    try:
        return int(CURSOR.read_text().strip())
    except Exception:
        return 0


def write_cursor(rowid: int) -> None:
    try:
        CURSOR.parent.mkdir(parents=True, exist_ok=True)
        CURSOR.write_text(str(rowid))
    except Exception:
        pass


def emit(issue: dict) -> None:
    line = (
        f"{when(issue['received_ms'])}  ISSUE  {issue['kind']}  "
        f"{issue['channel']} #{issue['message_id']}  [{issue['outcome']}"
        f"{('/' + issue['reason']) if issue['reason'] else ''}]  "
        f"{issue['text'][:120].replace(chr(10), ' / ')}"
    )
    print(line, flush=True)
    try:
        LOG.parent.mkdir(parents=True, exist_ok=True)
        with LOG.open("a", encoding="utf-8") as fh:
            fh.write(line + "\n")
    except Exception as exc:  # logging must never take the watcher down
        print(f"warn: could not write log: {exc}", file=sys.stderr, flush=True)
    if WEBHOOK:
        try:
            body = json.dumps(issue).encode("utf-8")
            req = urllib.request.Request(
                WEBHOOK, data=body, headers={"Content-Type": "application/json"}
            )
            urllib.request.urlopen(req, timeout=8).read()
        except Exception as exc:
            print(f"warn: webhook post failed: {exc}", file=sys.stderr, flush=True)


def classify(text: str, outcome: str, reason: str) -> str | None:
    """The kind of issue, or None when the row is healthy/benign."""
    if outcome not in DROPPED:
        return None
    if reason in BENIGN_REASONS:
        return None
    if outcome == "failed":
        # A broker rejection or an uncertain placement is always worth seeing.
        return "placement-failed"
    # ignored: only shout when it had the shape of a real order.
    if looks_tradeable(text):
        if reason == "NothingToManage":
            return "entry-read-as-management"
        if reason == "NotASignal":
            return "tradeable-but-ignored"
        return "tradeable-but-refused"
    return None


def scan(conn: sqlite3.Connection, after_id: int) -> tuple[list[dict], int]:
    rows = conn.execute(
        "SELECT id,received_ms,channel_id,message_id,payload,outcome "
        "FROM signal_journal WHERE id>?1 AND outcome IS NOT NULL ORDER BY id",
        (after_id,),
    ).fetchall()
    issues: list[dict] = []
    top = after_id
    for rowid, received_ms, channel_id, message_id, payload, outcome_raw in rows:
        top = max(top, rowid)
        try:
            p = json.loads(payload)
            o = json.loads(outcome_raw) if outcome_raw else {}
        except Exception:
            continue
        outcome = o.get("outcome", "")
        reason = o.get("reason", "") or ""
        text = p.get("text", "")
        kind = classify(text, outcome, reason)
        if kind:
            issues.append({
                "kind": kind,
                "received_ms": received_ms,
                "channel_id": channel_id,
                "channel": p.get("channel", ""),
                "message_id": message_id,
                "outcome": outcome,
                "reason": reason,
                "text": text,
            })
    return issues, top


def main() -> None:
    # The channels post emoji; a Windows console is cp1252 and would crash the
    # watcher on the first 🟢. Force UTF-8 and never let an odd glyph stop it.
    for stream in (sys.stdout, sys.stderr):
        try:
            stream.reconfigure(encoding="utf-8", errors="replace")
        except Exception:
            pass
    if not LEDGER.exists():
        print(f"no ledger at {LEDGER}; is the desk running?", file=sys.stderr)
        sys.exit(1)
    conn = sqlite3.connect(f"file:{LEDGER}?mode=ro", uri=True)
    cursor = read_cursor()
    if cursor == 0:
        # First run: start at the current tip so we watch forward, not the
        # whole backlog. Use --backfill to sweep history once.
        if "--backfill" not in sys.argv:
            row = conn.execute("SELECT COALESCE(MAX(id),0) FROM signal_journal").fetchone()
            cursor = row[0] if row else 0
    print(
        f"signal_watch: watching {LEDGER.name} from id>{cursor}, every {POLL_SECONDS}s"
        + (f", posting to webhook" if WEBHOOK else ""),
        flush=True,
    )
    while True:
        try:
            issues, top = scan(conn, cursor)
            for issue in issues:
                emit(issue)
            if top > cursor:
                cursor = top
                write_cursor(cursor)
        except Exception as exc:
            print(f"warn: scan failed: {exc}", file=sys.stderr, flush=True)
        time.sleep(POLL_SECONDS)


if __name__ == "__main__":
    main()
