"""Score chosen settings combinations from a saved gd-config-fit run, fold by fold.

    python tools/config_fit_combos.py data/audit/config-fit-scores.json

The grid order below must match grid() in gd-config-fit.rs.
"""

from __future__ import annotations

import json
import sys

MANAGE = ["mgmt-live", "be-off", "be20-hold", "be40-hold", "be20-trail30", "be40-trail30", "be40total-hold"]
GRID = [(rs, layers, bt, lock, ladder, m)
        for rs in (False, True) for layers in (3, 1) for bt in range(7)
        for lock in (None, 5, 10, 20, 30) for ladder in (True, False) for m in MANAGE]
INDEX = {g: i for i, g in enumerate(GRID)}
NOW = (False, 3, 2, 5, True, "mgmt-live")
COMBOS = [
    NOW,
    (True, 3, 2, 5, True, "mgmt-live"),
    (True, 1, 2, 5, True, "mgmt-live"),
    (True, 1, 4, 5, True, "mgmt-live"),
    (True, 1, 4, 5, True, "be20-trail30"),
    (True, 1, 4, 20, True, "be20-trail30"),
    (True, 1, 0, None, True, "be-off"),
    (False, 3, 2, 5, True, "be40total-hold"),
    (False, 3, 4, None, True, "be40total-hold"),
    (False, 3, 0, None, True, "be40total-hold"),
    (True, 3, 4, None, True, "be40total-hold"),
    (True, 1, 4, None, True, "be40total-hold"),
]


def name(g) -> str:
    rs, layers, bt, lock, ladder, m = g
    return " ".join([
        "needs-sl" if rs else "any-sl", f"layers{layers}", "no-tp" if bt == 0 else f"tp{bt}",
        "nolock" if lock is None else f"lock{lock}", "ladder" if ladder else "noladder", m,
    ])


def main() -> int:
    channels = json.load(open(sys.argv[1] if len(sys.argv) > 1 else "data/audit/config-fit-scores.json", encoding="utf-8"))
    folds = len(channels[0]["folds"][0])
    net = lambda c, g, f: c["folds"][INDEX[g]][f]["net"]
    now = [sum(net(c, NOW, f) for c in channels) for f in range(folds)]
    print("every channel, net per fold")
    for g in COMBOS:
        per = [sum(net(c, g, f) for c in channels) for f in range(folds)]
        trades = sum(c["folds"][INDEX[g]][f]["trades"] for c in channels for f in range(folds))
        better = sum(a > b for a, b in zip(per, now))
        print(f"  {name(g):<46} {' '.join(f'{x:7.0f}' for x in per)}  total {sum(per):7.0f}  trades {trades:5}  better {better}/{folds}")
    print("\nper channel, total net (trades)")
    for c in channels:
        cells = []
        for g in COMBOS:
            total = sum(net(c, g, f) for f in range(folds))
            trades = sum(c["folds"][INDEX[g]][f]["trades"] for f in range(folds))
            cells.append(f"{total:7.0f} ({trades:3})")
        print(f"  {c['name'][:30]:<30} " + "  ".join(cells))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
