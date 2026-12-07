"""Draw a hold-out sample per channel: messages the readers were not tuned on.

The hand labels in data/labels/sample are each channel's latest messages, so a
reader can score 100% on them and still miss how the channel wrote months ago.
This takes, per channel, contiguous blocks (so replies keep their context)
spread across the part of the history the labelled sample does not cover, and
writes them where gd-parse-score can read them once labelled:

    data/labels/holdout/sample/<channel>.jsonl

    python tools/make_holdout.py [per_channel=200] [block=50]
"""
import json
import pathlib
import sys

per_channel = int(sys.argv[1]) if len(sys.argv) > 1 else 200
block = int(sys.argv[2]) if len(sys.argv) > 2 else 50
full = pathlib.Path("data/signals-full")
labelled = pathlib.Path("data/labels/sample")
out = pathlib.Path("data/labels/holdout/sample")
out.mkdir(parents=True, exist_ok=True)

for f in sorted(full.glob("*.jsonl")):
    msgs = [json.loads(l) for l in f.open(encoding="utf-8")]
    msgs.sort(key=lambda m: m["id"])
    cid = str(msgs[0]["channel_id"])
    seen = set()
    for lf in labelled.glob(f"{cid}_*.jsonl"):
        seen |= {json.loads(l)["id"] for l in lf.open(encoding="utf-8")}
    rest = [m for m in msgs if m["id"] not in seen]
    blocks = max(1, per_channel // block)
    if len(rest) <= per_channel:
        chosen = rest
    else:
        step = (len(rest) - block) / max(1, blocks - 1)
        chosen = []
        for b in range(blocks):
            start = int(b * step)
            chosen.extend(rest[start:start + block])
    stem = f.stem
    labelled_stem = next((p.stem for p in labelled.glob(f"{cid}_*.jsonl")), stem)
    with (out / f"{labelled_stem}.jsonl").open("w", encoding="utf-8", newline="\n") as fh:
        for m in chosen:
            fh.write(json.dumps(m, ensure_ascii=False) + "\n")
    print(f"{labelled_stem[:40]:<40} {len(chosen):>4} of {len(rest)} unlabelled, {chosen[0]['date'][:10]} .. {chosen[-1]['date'][:10]}")
