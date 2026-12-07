"""Each approved channel's steadiest setting from a gd-config-fit --money run,
as the exact channel settings to set. Prints; applies nothing.

    python tools/recommended_setups.py [--scores data/audit/money2-scores.json]
        [--signals data/signals] [--out PATCH.json]

The rule the owner chose: among settings with 10 or more trades, a partial
plan only at 0.10 lots on the first entry (a setting with no partial is the
same at any lot), and no quick-target setting (those exist only in the
replay), take the ones within 75% of the channel's best total and choose the
one profitable in the largest share of the periods it traded in; ties go to
more profitable periods, then more money.

The settings are a port of `Knobs::apply` in
crates/talyon-core/src/bin/gd-config-fit.rs: only the keys it sets, and
only as it sets them. tests/test_recommended_setups.py checks the port
against the Rust itself (`gd-config-fit --print-apply`).

The output is a patch keyed by channel id: each channel's keys to write over
its settings. Channels to run as signals only get `mode: "notify"` and
nothing else; the approved channels get no `mode`, so whatever they run on
now stays.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import money_html as words  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent

# Channel names (as in their exports) to fit, and to set to signals only. Both
# are empty: the channels the last run chose for have gone. Choose them from a
# new walk-forward run (a channel whose steadier setting also won out of
# sample) and pass them with --approve / --signals-only.
APPROVED: list[str] = []
SIGNALS_ONLY: list[str] = []

LOT = 0.10
MIN_TRADES = 10
MARGIN = 0.75
# Pounds per pip per lot on gold at the broker, as the money page uses.
PIP_GBP_PER_LOT = 7.466

# What `Manage::Off` stores for "no breakeven": a distance never reached.
BREAKEVEN_OFF = 1e9


def knobs_patch(k: dict) -> dict:
    """The ChannelConfig keys `Knobs::apply` sets for these knobs, and their values.

    `as_is` is the channel unchanged. The replay-only fields (first lot, quick
    target) are not settings the engine keeps and are left out.
    """
    if k["as_is"]:
        return {}
    e = k["exit"]
    patch = {
        "take_profit_plan": [dict(target=s["target"], close_pct=s["close_pct"], stop_after=s["stop_after"]) for s in k["plan"]],
        "zone_entry": k["zone"],
        "require_stated_stop": k["require_stop"],
        "range_layers": k["layers"],
        "max_layers": k["layers"],
        "exit": {
            "broker_target": e["broker_target"],
            "lock_at_first_pips": e["lock_at_first_pips"],
            "ladder": e["ladder"],
            "bank_total_pips": e["bank_total_pips"],
            "stagger_targets": e["stagger_targets"],
        },
        "layer_weights": list(k["weights"]),
        "entry_offset_pips": k["offset"],
        "offset_moves_stop": bool(k.get("offset_moves", False)),
    }
    entries, gap = k["ladder"]
    if entries > 1:
        patch["ladder_layers"] = entries
        patch["layer_gap_pips"] = gap
    m = k["manage"]
    if m == "Live":
        pass
    elif m == "Off":
        patch.update(breakeven_at_pips=BREAKEVEN_OFF, breakeven_at_r=0.0)
    elif "Hold" in m:
        patch.update(breakeven_at_pips=m["Hold"], breakeven_at_r=0.0, after_breakeven="hold")
    elif "HoldTotal" in m:
        patch.update(breakeven_at_pips=m["HoldTotal"], breakeven_at_r=0.0, breakeven_on_total=True, after_breakeven="hold")
    elif "Trail" in m:
        be, trail = m["Trail"]
        patch.update(breakeven_at_pips=be, breakeven_at_r=0.0, after_breakeven="trail", trail_pips=trail, trail_r=0.0)
    else:
        raise ValueError(f"management not handled: {m}")
    return patch


def eligible(k: dict) -> bool:
    if k["quick"] > 0:
        return False
    return not k["plan"] or abs(k["lot"] - LOT) < 1e-9


def steadiest(channel: dict, knobs: list[dict]) -> tuple[dict, dict] | None:
    """(best by money, the steadiest near it), each a row of facts, or None with no setting of 10+ trades."""
    rows = []
    for i, (folds, risk) in enumerate(zip(channel["folds"], channel["risk"])):
        k = knobs[i]["knobs"]
        if not eligible(k):
            continue
        trades = sum(f["trades"] for f in folds)
        if trades < MIN_TRADES:
            continue
        active = [f for f in folds if f["trades"] > 0]
        rows.append(dict(
            index=i, trades=trades, wins=sum(f["wins"] for f in folds), net=sum(f["net"] for f in folds),
            up=sum(1 for f in active if f["net"] > 0), active=len(active), drop=risk["drop"],
            periods=[round(f["net"]) for f in folds],
        ))
    if not rows:
        return None
    best = max(rows, key=lambda r: r["net"])
    near = [r for r in rows if best["net"] > 0 and r["net"] >= best["net"] * MARGIN]
    pick = max(near or [best], key=lambda r: (r["up"] / max(1, r["active"]), r["up"], r["net"]))
    return best, pick


def channel_ids(signals_dir: Path) -> dict[str, int]:
    """Channel name -> id, from each export's first line (the file names mangle '&' and ':')."""
    out = {}
    for f in sorted(signals_dir.glob("*.jsonl")):
        with f.open(encoding="utf-8") as fh:
            first = json.loads(fh.readline())
        out[first["channel"]] = int(f.name.split("_", 1)[0])
    return out


def pounds(pips: float) -> str:
    return f"£{pips * LOT * PIP_GBP_PER_LOT:,.0f}"


def describe(name: str, k: dict, best: dict, pick: dict) -> str:
    rules = ["as set up now"] if k["as_is"] else [runner(k) if field == "exit" and runner(k) else fn(k) for field, fn in words.FIELDS]
    lines = [
        f"{name}",
        f"  Chosen: {pounds(pick['net'])} over the test at {LOT:.2f} lots, {pick['trades']} trades, "
        f"{100 * pick['wins'] / pick['trades']:.0f}% won, profitable in {pick['up']} of {pick['active']} periods "
        f"(pips per period {pick['periods']}), worst drop {pounds(pick['drop'])}.",
    ]
    if best["index"] != pick["index"]:
        lines.append(f"  The most money was {pounds(best['net'])} ({best['trades']} trades, profitable in "
                     f"{best['up']} of {best['active']} periods); this one gives up a little for steadier periods.")
    lines += [f"  - {r}" for r in rules]
    return "\n".join(lines)


def runner(k: dict) -> str | None:
    """With a partial plan the broker's take-profit is not the policy's: the
    engine (take_profit::broker_target) moves it to the first posted target
    past the plan's last step, so the rest can run. None without a plan."""
    e = k["exit"]
    if not k["plan"] or e["stagger_targets"] or e["broker_target"] == 0 or k["quick"] > 0:
        return None
    rest = 100 - sum(s["close_pct"] for s in k["plan"])
    n = max(e["broker_target"], max(s["target"] for s in k["plan"]) + 1)
    return f"The other {rest:.0f}% closes at TP{n} if the channel posts one; if not, it runs until its stop is hit"


def build(scores: list[dict], knobs: list[dict], ids: dict[str, int],
          approved: list[str] | None = None, signals_only: list[str] | None = None) -> tuple[dict, list[str]]:
    by_name = {c["name"]: c for c in scores}
    patch, summary = {}, []
    for name in APPROVED if approved is None else approved:
        found = steadiest(by_name[name], knobs)
        if found is None:
            summary.append(f"{name}\n  No setting with {MIN_TRADES}+ trades: left as it is.")
            continue
        best, pick = found
        k = knobs[pick["index"]]["knobs"]
        patch[str(ids[name])] = knobs_patch(k)
        summary.append(f"[{ids[name]}] " + describe(name, k, best, pick) + f"\n  (fit tool's name: {knobs[pick['index']]['name']})")
    for name in SIGNALS_ONLY if signals_only is None else signals_only:
        patch[str(ids[name])] = {"mode": "notify"}
        summary.append(f"[{ids[name]}] {name}\n  Signals only: set to Ask me (notify). Nothing it posts is traded without a tap; "
                       "its trading rules are left as they are.")
    return patch, summary


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--scores", default=str(ROOT / "data" / "audit" / "money2-scores.json"))
    ap.add_argument("--signals", default=str(ROOT / "data" / "signals"))
    ap.add_argument("--out", default="")
    ap.add_argument("--approve", action="append", help="a channel name to fit (repeat for more)")
    ap.add_argument("--signals-only", action="append", help="a channel name to set to signals only (repeat for more)")
    args = ap.parse_args()
    scores = json.loads(Path(args.scores).read_text(encoding="utf-8"))
    knobs = json.loads(Path(args.scores + ".knobs.json").read_text(encoding="utf-8"))
    patch, summary = build(scores, knobs, channel_ids(Path(args.signals)), args.approve, args.signals_only)
    text = json.dumps(patch, indent=1, ensure_ascii=False)
    if args.out:
        Path(args.out).write_text(text + "\n", encoding="utf-8")
    sys.stdout.reconfigure(encoding="utf-8")
    print(text)
    print()
    print("\n\n".join(summary))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
