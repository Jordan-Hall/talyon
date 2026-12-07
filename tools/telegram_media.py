"""Download the photos the signal channels posted, with an index.

    python tools/telegram_media.py data/telegram-media [--channel ID ...]

The channels post their daily and weekly results as images, which the text
export skips. This saves every photo a channel posted, as
<out>/<channel id>/<message id>.jpg, and writes <out>/index.jsonl with each
photo's channel, message id, time, caption and reply, so the results can be
read and set against the calls (tools/claims_check.py --images).

It uses the watcher's Telegram session, and only one client may use that at a
time: stop the watcher first (data/audit/media_at_break.ps1 does, and restarts
it after).
"""

from __future__ import annotations

import argparse
import asyncio
import json
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import telegram_signals as ts  # noqa: E402


async def run(out: pathlib.Path, wanted: set[int] | None) -> int:
    out.mkdir(parents=True, exist_ok=True)
    index = out / "index.jsonl"
    seen = set()
    if index.exists():
        for line in index.open(encoding="utf-8"):
            r = json.loads(line)
            seen.add((r["channel_id"], r["id"]))
    c = await ts.client()
    total = 0
    with index.open("a", encoding="utf-8") as fh:
        async for d in c.iter_dialogs():
            if not ts.is_feed(d) or (wanted is not None and d.id not in wanted):
                continue
            folder = out / str(d.id)
            folder.mkdir(exist_ok=True)
            n = 0
            async for m in c.iter_messages(d.id, reverse=True):
                if not getattr(m, "photo", None) or (d.id, m.id) in seen:
                    continue
                path = folder / f"{m.id}.jpg"
                await m.download_media(file=str(path))
                fh.write(json.dumps({
                    "channel_id": d.id, "channel": d.name, "id": m.id, "date": m.date.isoformat(),
                    "caption": m.message or "", "reply_to": getattr(m.reply_to, "reply_to_msg_id", None) if m.reply_to else None,
                    "path": str(path),
                }, ensure_ascii=False) + "\n")
                fh.flush()
                n += 1
            total += n
            print(f"{d.name}: {n} photos", flush=True)
    await c.disconnect()
    print(f"{total} photos saved", flush=True)
    return 0


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--channel", nargs="*", type=int)
    a = ap.parse_args()
    return asyncio.run(run(pathlib.Path(a.out), set(a.channel) if a.channel else None))


if __name__ == "__main__":
    raise SystemExit(main())
