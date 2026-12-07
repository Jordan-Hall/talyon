"""The settings a focused money run tries at every offset and lot size.

    python tools/matrix_focus.py data/audit/money2-scores.json data/audit/focus.json [--top 15]

For each channel, the best settings by money and the steadiest (the most
periods in profit among those near the best) from an earlier money run, named
without their offset or lot (gd-config-fit's focus_base), so the focused run
(`gd-config-fit ... --money --focus FILE`) tries each at every offset, with
the stop kept or moved, and at every lot from 0.01 to 1.00.
"""

from __future__ import annotations

import json
import re
import sys


def base(name: str) -> str:
    return re.sub(r" @\d+\.\d\d", "", re.sub(r" off\d+(sl)?", "", name))


def main(argv: list[str]) -> None:
    scores_path, out_path = argv[0], argv[1]
    top = int(argv[argv.index("--top") + 1]) if "--top" in argv else 15
    scores = json.load(open(scores_path, encoding="utf-8"))
    knobs = json.load(open(scores_path + ".knobs.json", encoding="utf-8"))
    keep: set[str] = set()
    for ch in scores:
        rows = []
        for i, folds in enumerate(ch["folds"]):
            k = knobs[i]["knobs"]
            if k["as_is"] or k["quick"] > 0:
                continue
            trades = sum(f["trades"] for f in folds)
            if trades < 10:
                continue
            net = sum(f["net"] for f in folds)
            active = [f for f in folds if f["trades"] > 0]
            up = sum(1 for f in active if f["net"] > 0)
            rows.append((knobs[i]["name"], net, up / max(1, len(active)), up))
        by_net = sorted(rows, key=lambda r: -r[1])
        best = by_net[0][1] if by_net else 0
        near = [r for r in rows if best > 0 and r[1] >= 0.75 * best]
        steady = sorted(near, key=lambda r: (-r[2], -r[3], -r[1]))
        for name, *_ in by_net[:top] + steady[:top]:
            keep.add(base(name))
    json.dump(sorted(keep), open(out_path, "w", encoding="utf-8"), indent=0)
    plans = sum(1 for n in keep if " plan" in n)
    print(f"{len(keep)} base settings ({plans} with partial closes); about "
          f"{(len(keep) - plans) * 7 + plans * 7 * 8} settings at 7 offsets and 8 lots")


if __name__ == "__main__":
    main(sys.argv[1:])
