"""Turn a saved gd-config-fit --matrix run into the tables that decide it.

    python tools/matrix_report.py data/audit/matrix-scores.json > reports/SIGNAL_MATRIX.md

For every channel, and for all channels together:

* what each lever is worth: for each value of each setting (entry offset,
  layering, lots, exit, breakeven and trail, stated stop), the best result and
  the median result with that value fixed;
* the best settings, with how many of the five periods each was positive and
  beat what runs now. A total carried by one period is luck, not an edge.

Results are in pips of the first layer's lots (0.01 lots: 1 pip = $0.10 gold).
"""

from __future__ import annotations

import json
import statistics
import sys
from collections import defaultdict

FOLDS = 5


def levers(name: str) -> dict[str, str]:
    """Split a setting's name into its levers, e.g.
    'any-sl ours3x30w1:2:4 tp4 lock0 ladder be40-trail30 bank40 off30'."""
    t = name.split()
    out = {"stop": t[0], "layering": t[1], "exit": "", "manage": "", "offset": "off0"}
    rest = t[2:]
    exit_bits = []
    for tok in rest:
        if tok.startswith("off"):
            out["offset"] = tok
        elif tok.startswith("be") or tok == "mgmt-live":
            out["manage"] = tok
        else:
            exit_bits.append(tok)
    out["exit"] = " ".join(exit_bits)
    lay = out["layering"]
    out["lots"] = "doubling" if lay.endswith("w1:2:4") or lay.endswith("x1:2:4") else "equal"
    out["layering"] = lay.replace("w1:2:4", "").replace("x1:2:4", "")
    return out


def fmt(x: float) -> str:
    return f"{x:+,.0f}"


def main() -> int:
    path = sys.argv[1] if len(sys.argv) > 1 else "data/audit/matrix-scores.json"
    channels = json.load(open(path, encoding="utf-8"))
    names = json.load(open(path + ".names.json", encoding="utf-8"))
    now = len(names) - 1
    parsed = [levers(n) for n in names]

    def per_fold(scores, k):
        return [scores[k][f]["net"] for f in range(FOLDS)], sum(scores[k][f]["trades"] for f in range(FOLDS)), \
            sum(scores[k][f]["wins"] for f in range(FOLDS))

    pooled = [[{"net": sum(c["folds"][k][f]["net"] for c in channels),
                "trades": sum(c["folds"][k][f]["trades"] for c in channels),
                "wins": sum(c["folds"][k][f]["wins"] for c in channels)} for f in range(FOLDS)] for k in range(len(names))]
    books = [("All channels together", pooled)] + [(c["name"], c["folds"]) for c in channels]

    print("# Signal settings matrix — every lever, on real ticks\n")
    print(f"{len(names) - 1:,} settings per channel, 5 time periods, the channel's own trade management followed in all of them.")
    print("Pips of the first layer's lots (0.01 lot: 1 pip = $0.10 on gold). 'Periods +' = periods in profit; "
          "'beats now' = periods better than the settings live on 22 Sep.\n")
    for title, scores in books:
        now_f, now_t, _ = per_fold(scores, now)
        rows = []
        for k in range(len(names) - 1):
            f, t, w = per_fold(scores, k)
            if t == 0:
                continue
            rows.append((sum(f), k, f, t, w))
        if not rows:
            continue
        print(f"\n## {title}\n")
        print(f"Running now: {fmt(sum(now_f))} over {now_t} trades.\n")
        print("### What each lever is worth\n")
        print("| Lever | Value | Best | Median |")
        print("|---|---|---|---|")
        for lever in ("offset", "layering", "lots", "exit", "manage", "stop"):
            groups = defaultdict(list)
            for total, k, *_ in rows:
                groups[parsed[k][lever]].append(total)
            for value, totals in sorted(groups.items(), key=lambda kv: -max(kv[1])):
                print(f"| {lever} | {value} | {fmt(max(totals))} | {fmt(statistics.median(totals))} |")
        print("\n### Best settings\n")
        print("| Setting | Total | Trades | Won | Periods + | Beats now | By period |")
        print("|---|---|---|---|---|---|---|")
        rows.sort(key=lambda r: -r[0])
        for total, k, f, t, w in rows[:10]:
            positive = sum(x > 0 for x in f)
            beats = sum(a > b for a, b in zip(f, now_f))
            print(f"| {names[k]} | {fmt(total)} | {t} | {100 * w / max(t, 1):.0f}% | {positive}/5 | {beats}/5 | "
                  + " ".join(fmt(x) for x in f) + " |")
        steady = [r for r in rows if sum(x > 0 for x in r[2]) >= 4 and r[3] >= 20]
        if steady:
            total, k, f, t, w = max(steady, key=lambda r: r[0])
            print(f"\nSteadiest winner (positive in 4+ of 5 periods, 20+ trades): **{names[k]}**, {fmt(total)} over {t} trades, "
                  + " ".join(fmt(x) for x in f) + ".")
        else:
            print("\nNo setting is positive in 4 or more of the 5 periods with 20+ trades.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
