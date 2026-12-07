"""Put labelled shorthand prices in the right hundred, by the market at the time.

Channels write "SL 98" for 4398 or 4498, whichever is near the market when the
message is posted. A labeller without the market to hand can pick the wrong
hundred; the market settles it. A labelled price more than $50 from the M1
close at posting time is moved by whole hundreds to the nearest one, unless the
message writes that price out in full, which settles it the other way. A
message posted more than three hours after the last candle (past the daily
break) has no market to compare with and is
left alone. Every change is printed.

    python tools/fix_label_prices.py data/labels data/xauusd_m1_from_ticks.csv,data/xauusd_m5.csv
"""

from __future__ import annotations

import bisect
import datetime
import glob
import json
import os
import sys


def main() -> int:
    labels_dir = sys.argv[1] if len(sys.argv) > 1 else "data/labels"
    bars_paths = sys.argv[2] if len(sys.argv) > 2 else "data/xauusd_m1_from_ticks.csv,data/xauusd_m5.csv"
    bars = {}
    for bars_path in reversed(bars_paths.split(",")):
        with open(bars_path.strip(), encoding="utf-8") as fh:
            next(fh)
            for line in fh:
                f = line.split(",")
                bars[int(f[1])] = float(f[5])
    times = sorted(bars)
    closes = [bars[t] for t in times]

    def market(t: int) -> float | None:
        i = bisect.bisect_right(times, t)
        if not i or t > times[-1] + 3 * 3600:
            return None
        return closes[i - 1] if t - times[i - 1] < 3 * 86_400 else None

    def near(p, m, text):
        if not isinstance(p, (int, float)) or m is None or abs(p - m) <= 50:
            return p
        if f"{p:g}" in text:
            return p
        return p + round((m - p) / 100.0) * 100.0

    changed = 0
    for lf in sorted(glob.glob(os.path.join(labels_dir, "*.labels.jsonl"))):
        stem = os.path.basename(lf).replace(".labels.jsonl", "")
        sample, texts = {}, {}
        for line in open(os.path.join(labels_dir, "sample", stem + ".jsonl"), encoding="utf-8"):
            m = json.loads(line)
            texts[m["id"]] = m.get("text", "")
            sample[m["id"]] = int(datetime.datetime.fromisoformat(m["date"]).replace(tzinfo=datetime.timezone.utc).timestamp())
        out = []
        for line in open(lf, encoding="utf-8"):
            lab = json.loads(line)
            m = market(sample.get(lab["id"], 0))
            text = texts.get(lab["id"], "")
            before = json.dumps(lab)
            for key in ("entries", "targets"):
                if isinstance(lab.get(key), list):
                    lab[key] = [near(p, m, text) for p in lab[key]]
            if lab.get("stop") is not None:
                lab["stop"] = near(lab["stop"], m, text)
            if json.dumps(lab) != before:
                changed += 1
                print(f"{stem[:32]} #{lab['id']}: market {m:.2f} -> entries {lab.get('entries')} stop {lab.get('stop')}")
            out.append(json.dumps(lab, ensure_ascii=False))
        with open(lf, "w", encoding="utf-8") as fh:
            fh.write("\n".join(out) + "\n")
    print(f"{changed} labels moved to the market's hundred")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
