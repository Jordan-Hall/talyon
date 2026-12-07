"""Build the signal money matrix page from a gd-config-fit --money run.

    python tools/money_html.py OUT.html --scores data/audit/money-scores.json \
        [--broker data/xauusd_broker.json] [--commit abc1234]

Every setting of every channel, in pips and in pounds at the lot size the
reader picks, with the worst drop, the smallest account that carries it and
the five test periods. Each rule is written out in plain English; the codes
the fit tool uses never reach the page.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
from pathlib import Path

TEMPLATE = Path(__file__).with_name("money_html_template.html")

STOP = ["Takes every call; a call with no stop gets the desk's default stop", "Only calls that state a stop loss"]


def entries(k):
    n, gap = k["ladder"]
    if n > 1:
        return f"{n} entries, each {gap:.0f} pips further against you"
    if k["layers"] > 1:
        return f"The channel's own layers, up to {k['layers']} entries across its zone"
    return "One entry"


def layer_lots(k):
    if k["ladder"][0] <= 1 and k["layers"] <= 1:
        return "Single entry"
    w = k["weights"]
    if not w:
        return "Same lots on every entry"
    return {"1:2:4": "Doubling deeper (1 : 2 : 4)", "1:2:3": "Growing deeper (1 : 2 : 3)"}.get(":".join(f"{x:.0f}" for x in w), ":".join(f"{x:.0f}" for x in w))


def exit_rule(k):
    e = k["exit"]
    if k["quick"] > 0:
        return "What is left closes at the channel's TP1" if e["broker_target"] == 2 else "What is left closes at the channel's TP2"
    if e["stagger_targets"]:
        return "Each entry takes its own target: deepest at TP1, next at TP2, and so on"
    if e["bank_total_pips"]:
        return f"Everything closes once the entries together are {e['bank_total_pips']:.0f} pips up"
    if e["broker_target"] == 0:
        return "No take-profit; the stop is moved up and the trade ends on it"
    words = f"Everything closes at TP{e['broker_target']}"
    if e["lock_at_first_pips"] is not None and e["broker_target"] > 1:
        words += "; at TP1 the stops move to the entry price"
    if e["ladder"] and e["broker_target"] > 2:
        words += ", then up behind each target"
    return words


def partials(k):
    plan = k["plan"]
    if not plan:
        return "No partial close"
    def share(s):
        at = f"+{k['quick']:.0f} pips" if k["quick"] > 0 and s["target"] == 1 else f"TP{s['target'] - (1 if k['quick'] > 0 else 0)}"
        return f"{s['close_pct']:.0f}% at {at}"
    words = ", then ".join(share(s) for s in plan)
    last = plan[-1]["stop_after"]
    if k["quick"] > 0:
        words += "; the rest keeps the original stop" if last == "keep" else "; the rest has its stop moved to the entry price"
    elif any(s["stop_after"] == "breakeven" for s in plan):
        words += "; the stop then goes to the entry price"
    return words


def manage(k):
    m = k["manage"]
    if m == "Live":
        return "Breakeven and trail as the channel runs on the desk"
    if m == "Off":
        return "No automatic breakeven or trail"
    if "Hold" in m:
        return f"Stop to the entry price at +{m['Hold']:.0f} pips"
    if "Trail" in m:
        be, trail = m["Trail"]
        return f"Stop to the entry price at +{be:.0f} pips, then {trail:.0f} pips behind the price"
    if "HoldTotal" in m:
        return f"All stops to the combined entry once the entries together are +{m['HoldTotal']:.0f} pips"
    return str(m)


def entry_price(k):
    if k["offset"] <= 0:
        return "At the posted price"
    stop = "its stop moved the same distance" if k.get("offset_moves") else "its stop left where the channel put it"
    return f"Waits for a price {k['offset']:.0f} pips better than posted, {stop}"


PARTIAL_FAMILIES = [
    "No partial close",
    "Part closed at the channel's own targets",
    "70% off at a fixed profit; the rest keeps its original stop",
    "70% off at a fixed profit; the rest moves its stop to the entry price",
    "50% off at a fixed profit; the rest moves its stop to the entry price",
]


def partial_family(k):
    plan = k["plan"]
    if not plan:
        return 0
    if k["quick"] <= 0:
        return 1
    if plan[0]["close_pct"] >= 70:
        return 2 if plan[-1]["stop_after"] == "keep" else 3
    return 4


LAYER_FAMILIES = [
    "One entry",
    "The channel's layers, same lots",
    "The channel's layers, doubling deeper",
    "Our own 3 entries 30 pips apart, same lots",
    "Our own 3 entries 30 pips apart, doubling deeper",
    "Our own 3 entries 30 pips apart, growing deeper (1 : 2 : 3)",
]


def layer_family(k):
    ours = k["ladder"][0] > 1
    if not ours and k["layers"] <= 1:
        return 0
    w = ":".join(f"{x:.0f}" for x in k["weights"])
    if not ours:
        return 2 if w == "1:2:4" else 1
    return {"": 3, "1:2:4": 4, "1:2:3": 5}.get(w, 3)


FIELDS = [("stop", lambda k: STOP[1 if k["require_stop"] else 0]), ("entries", entries), ("lots", layer_lots),
          ("exit", exit_rule), ("partials", partials), ("manage", manage), ("entry", entry_price)]


def encode(configs):
    legends = {name: [] for name, _ in FIELDS}
    codes = []
    for c in configs:
        k = c["knobs"]
        if k["as_is"]:
            codes.append([-1] * len(FIELDS) + [0, 0, -1, -1])
            continue
        row = []
        for name, fn in FIELDS:
            text = fn(k)
            if text not in legends[name]:
                legends[name].append(text)
            row.append(legends[name].index(text))
        row.append(k["lot"] if k["plan"] else 0)
        row.append(1 if k["plan"] else 0)
        row.append(partial_family(k))
        row.append(layer_family(k))
        codes.append(row)
    return legends, codes


def compact(channel):
    """Per config: [trades, wins, won, lost, long nights, short nights, drop, peak units, fold nets..., fold trades...]."""
    out = []
    for folds, risk in zip(channel["folds"], channel.get("risk") or [{"drop": 0, "peak_units": 0}] * len(channel["folds"])):
        t = sum(f["trades"] for f in folds)
        w = sum(f["wins"] for f in folds)
        won = sum(f["won"] for f in folds)
        lost = sum(f["lost"] for f in folds)
        ln = sum(f.get("long_nights", 0) for f in folds)
        sn = sum(f.get("short_nights", 0) for f in folds)
        out.append([t, w, round(won, 1), round(lost, 1), round(ln, 1), round(sn, 1), round(risk["drop"], 1),
                    round(risk["peak_units"], 2)] + [round(f["net"], 1) for f in folds] + [f["trades"] for f in folds])
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--scores", required=True)
    ap.add_argument("--broker", default="data/xauusd_broker.json")
    ap.add_argument("--fit", default="")
    ap.add_argument("--commit", default="")
    args = ap.parse_args()

    scores = json.loads(Path(args.scores).read_text(encoding="utf-8"))
    configs = json.loads(Path(args.scores + ".knobs.json").read_text(encoding="utf-8"))
    broker = json.loads(Path(args.broker).read_text(encoding="utf-8"))
    notes_path = Path(args.broker).with_name(Path(args.broker).stem + ".notes.json")
    notes = json.loads(notes_path.read_text(encoding="utf-8")) if notes_path.exists() else {}
    meta = json.loads(Path(args.scores + ".meta.json").read_text(encoding="utf-8"))
    legends, codes = encode(configs)

    data = {
        "generated": dt.datetime.now(dt.timezone.utc).strftime("%d %b %Y %H:%M UTC"),
        "commit": args.commit,
        "meta": meta,
        "broker": broker,
        "reference_price": notes.get("price", 4378.6),
        "fields": [name for name, _ in FIELDS],
        "legends": legends,
        "partial_families": PARTIAL_FAMILIES,
        "layer_families": LAYER_FAMILIES,
        "codes": codes,
        "channels": [{"name": c["name"], "s": compact(c)} for c in scores],
    }
    page = TEMPLATE.read_text(encoding="utf-8").replace("/*DATA*/null", json.dumps(data, separators=(",", ":")))
    Path(args.out).write_text(page, encoding="utf-8")
    print(f"{args.out}: {len(page) / 1e6:.1f} MB, {len(codes)} settings x {len(scores)} channels")


if __name__ == "__main__":
    main()
