"""Print a channel's labelled messages beside their labels.

    python tools/label_dump.py <channel-substring> [kind ...] [--ids 1,2,3]

With no kinds, prints every message that is not labelled "none".
"""
import json
import pathlib
import sys

sys.stdout.reconfigure(encoding="utf-8")
args = sys.argv[1:]
ids = set()
if "--ids" in args:
    i = args.index("--ids")
    ids = {int(x) for x in args[i + 1].split(",")}
    args = args[:i] + args[i + 2:]
needle, kinds = args[0], set(args[1:])
root = pathlib.Path("data/labels")
for lf in sorted(root.glob("*.labels.jsonl")):
    stem = lf.name.replace(".labels.jsonl", "")
    if needle.lower() not in stem.lower():
        continue
    msgs = [json.loads(l) for l in (root / "sample" / f"{stem}.jsonl").open(encoding="utf-8")]
    labels = [json.loads(l) for l in lf.open(encoding="utf-8")]
    print(f"== {stem}")
    for m, l in zip(msgs, labels):
        kind = l.get("kind", "none")
        wanted = m["id"] in ids or (kind in kinds if kinds else kind != "none")
        if not wanted:
            continue
        extra = {k: v for k, v in l.items() if k not in ("id", "kind", "note") and v not in (None, [], "")}
        print(f"#{m['id']} {kind} {json.dumps(extra, ensure_ascii=False)} | {m['text'].replace(chr(10), ' / ')[:220]}")
