"""Do the channels' daily results match their calls, replayed their way?

    python tools/claims_check.py data/signals-full data/audit/claims-calls.jsonl [--json out.json] [--images claims-images.jsonl]

The channels post a daily summary ("Signals Sent 15 / Winning 14 / SL 1 /
Potential Pips Gained 950"). Each summary is set against the calls posted
since that channel's previous summary, replayed tick by tick by gd-claims:

* calls, and each call's outcome the channel's way: a win is TP1 before the
  stop, or a close (or a moved stop) the channel called, in profit; a loss is
  the stop, or a close at a loss; within 2 pips of entry, break-even;
* pips counted the channel's way: the stop's pips on a loss; on a win, the
  furthest of its own targets reached before the stop, or, for a call with no
  targets, where the channel said to close it, else the peak;
* the peak before the stop, which is the most any count could claim;
* what our desk made of the same calls.

Weekly and multi-day summaries are left out: they double-count the days.
Summaries that exist only as images can be added as JSON lines
({"channel_id", "at", "sent", "wins", "sl", "be", "pips", "source"}).
"""

from __future__ import annotations

import json
import re
import sys
from collections import defaultdict
from datetime import datetime, timezone
from pathlib import Path

NUM = r"[+\-−]?\s*\d[\d,]*"


def number(s: str | None):
    if not s:
        return None
    s = s.replace("−", "-").replace(",", "").replace(" ", "")
    try:
        return float(s)
    except ValueError:
        return None


def field(text: str, patterns: list[str]):
    for p in patterns:
        m = re.search(p, text, re.I)
        if m:
            return number(m.group(1))
    return None


WEEKLY = re.compile(r"weekly|overall summary|week summary|this week|\d+(st|nd|rd|th)?\s+\w+\s*[-–]\s*\d+(st|nd|rd|th)?\s+\w+", re.I)


def sections(text: str) -> list[str]:
    """A summary split where a new block starts giving its own "sent" count.

    One post may carry a second person's results after the first, or several
    periods and a total in one message.
    """
    blocks, cur, has_sent = [], [], False
    for line in text.splitlines():
        if "sent" in line.lower() and has_sent:
            # The block's heading lines, since the last blank line, go with the new block.
            head = []
            while cur and not cur[-1].strip():
                head.insert(0, cur.pop())
            while cur and cur[-1].strip():
                head.insert(0, cur.pop())
            blocks.append("\n".join(cur))
            cur, has_sent = head, False
        has_sent = has_sent or "sent" in line.lower()
        cur.append(line)
    blocks.append("\n".join(cur))
    return [b for b in blocks if b.strip()]


def recap(text: str):
    """The figures in a daily summary, or None if it is not one.

    A post with several blocks counts its first (the channel's own), unless
    it ends in a "total" block: then the periods before it are listed, and the
    last of them is the one since the previous summary. Each line gives one
    figure by its word: signals sent, winners, stops, break even, pips.
    """
    blocks = sections(text.replace("’", "'"))
    total = [b for b in blocks if re.search(r"\btotal\b[^\n]*\n", b, re.I) and "sent" in b.lower()]
    pick = blocks[blocks.index(total[-1]) - 1] if total and blocks.index(total[-1]) > 0 else blocks[0] if blocks else None
    got = recap_block(pick) if pick else None
    if got and len(blocks) > 1:
        got["multi"] = True
    return got


def recap_block(t: str):
    # "won't" is not a win: a sentence holding "won't" and "100%" must not
    # read as 100 wins.
    t = re.sub(r"\bwon'?t\b", "will not", t, flags=re.I)
    parts = [p.strip().lower() for line in t.splitlines() for p in line.split(" / ") if p.strip()]
    got = {"sent": None, "wins": None, "sl": None, "be": None, "pips": None}

    def first_number(p):
        m = re.search(NUM, p)
        return number(m.group(0)) if m else None

    for p in parts:
        n = first_number(p)
        if n is None:
            continue
        if "pip" in p and any(w in p for w in ("gain", "won", "total", "potential", "secured")):
            # The number beside the word: "(150 Pips)", "pips gained +400".
            near = re.search(rf"({NUM})\s*(?:potential\s*)?pips?|pips?[^\d\n]{{0,24}}?({NUM})", p)
            if near and got["pips"] is None:
                got["pips"] = number(near.group(1) or near.group(2))
        elif "sent" in p:
            got["sent"] = n
        elif any(w in p for w in ("winning", "wins", " won", "win ")) and "rate" not in p and "pip" not in p:
            got["wins"] = n
        elif any(w in p for w in ("losing", "loss", "failed", "stop loss")) or re.search(r"\bsl\b", p):
            got["sl"] = n
        elif "break even" in p or re.search(r"\bbe\b", p):
            got["be"] = n
    if got["pips"] is None or (got["sent"] is None and got["wins"] is None):
        return None
    if WEEKLY.search(t) or (got["sent"] or 0) > 40:
        return None
    got["so_far"] = "so far" in t.lower()
    return got


def their_way(c: dict) -> float:
    """A call's pips as the channel counts them."""
    if not c.get("filled"):
        return 0.0
    if c["first"] == "sl":
        return -c["sl_pips"]
    if c["first"] == "tp1":
        if c.get("targets_stated") and c.get("tp_pips") is not None:
            return c["tp_pips"]
        return c["close_pips"] if c.get("close_pips") is not None else c["peak_pips"]
    return c["close_pips"] if c.get("close_pips") is not None else 0.0


def outcome(c: dict) -> str:
    """win, be or sl, as a channel scores a call: a close or moved stop in
    profit is a win, one within 2 pips of entry a break-even."""
    if c["first"] == "tp1":
        return "win"
    if c["first"] == "sl":
        return "sl"
    p = c.get("close_pips")
    if p is None:
        return "open"
    return "win" if p > 2 else "sl" if p < -2 else "be"


def their_way_layers(c: dict) -> float:
    """The same, adding up every layer that filled, as the channels do."""
    if not c.get("filled"):
        return 0.0
    if c["first"] == "sl":
        return -(c.get("layer_sl_pips") or c["sl_pips"])
    if c["first"] == "tp1":
        if c.get("targets_stated") and c.get("layer_tp_pips") is not None:
            return c["layer_tp_pips"]
        n = max(1, c.get("layers_filled") or 1)
        return (c["close_pips"] * n) if c.get("close_pips") is not None else c.get("layer_peak_pips", c["peak_pips"])
    return (c["close_pips"] * max(1, c.get("layers_filled") or 1)) if c.get("close_pips") is not None else 0.0


def day(ts: int) -> str:
    return datetime.fromtimestamp(ts, timezone.utc).strftime("%Y-%m-%d %H:%M")


def main() -> int:
    args = sys.argv[1:]
    sig_dir, calls_path = Path(args[0]), Path(args[1])
    out_json = args[args.index("--json") + 1] if "--json" in args else None
    images = args[args.index("--images") + 1] if "--images" in args else None
    calls = defaultdict(list)
    for line in calls_path.open(encoding="utf-8"):
        c = json.loads(line)
        calls[c["channel_id"]].append(c)
    recaps = defaultdict(list)
    names = {}
    for f in sorted(sig_dir.glob("*.jsonl")):
        for line in f.open(encoding="utf-8"):
            m = json.loads(line)
            names[m["channel_id"]] = m["channel"]
            r = recap(m["text"])
            if r:
                at = int(datetime.fromisoformat(m["date"]).timestamp())
                recaps[m["channel_id"]].append({**r, "at": at, "id": m["id"], "source": "text", "text": m["text"][:300]})
    if images and Path(images).exists():
        for line in Path(images).open(encoding="utf-8"):
            r = json.loads(line)
            recaps[r["channel_id"]].append(r)

    report = []
    for cid, rs in recaps.items():
        rs.sort(key=lambda r: r["at"])
        cs = sorted(calls.get(cid, []), key=lambda c: c["at"])
        prev = None
        last = None
        for r in rs:
            # The same summary posted again (some post each twice) is one day.
            key = (r.get("sent"), r.get("wins"), r.get("pips"))
            if last and key == last[0] and r["at"] - last[1] < 30 * 3600:
                continue
            last = (key, r["at"])
            # "Today's results so far" is the day to date: it replaces an
            # earlier one of the same day, and counts from the day's start.
            day_start = r["at"] - r["at"] % 86_400
            if r.get("so_far"):
                if report and report[-1]["channel_id"] == cid and report[-1]["at"] >= day_start and report[-1].get("so_far"):
                    report.pop()
                prev = min(prev or day_start, day_start)
            # The calls since the previous summary, but no more than a day back.
            start = max(prev or 0, r["at"] - 24 * 3600)
            window = [c for c in cs if start < c["at"] <= r["at"]]
            prev = r["at"]
            filled = [c for c in window if c.get("filled")]
            report.append({
                "channel": names.get(cid, str(cid)), "channel_id": cid, "at": r["at"], "day": day(r["at"]), "source": r.get("source", "text"),
                "claim": {k: r.get(k) for k in ("sent", "wins", "sl", "be", "pips")},
                "replay": {
                    "calls": len(window), "filled": len(filled),
                    "wins": sum(outcome(c) == "win" for c in filled), "sl": sum(outcome(c) == "sl" for c in filled),
                    "be": sum(outcome(c) == "be" for c in filled),
                    "pips": round(sum(their_way(c) for c in filled)), "peak": round(sum(c["peak_pips"] for c in filled)),
                    "layered": round(sum(their_way_layers(c) for c in filled)),
                    "layer_peak": round(sum(c.get("layer_peak_pips", c["peak_pips"]) for c in filled)),
                    "desk": round(sum(c["desk_pips"] or 0 for c in window)),
                },
                "text": r.get("text", ""), "so_far": bool(r.get("so_far")),
            })

    by_ch = defaultdict(list)
    for row in report:
        by_ch[row["channel"]].append(row)
    for ch, rows in sorted(by_ch.items()):
        print(f"\n== {ch}: {len(rows)} daily summaries")
        print(f"  {'summary (UTC)':<17} {'sent':>5} {'won':>4} {'SL':>3} {'pips':>6} | {'calls':>5} {'won':>4} {'SL':>3} {'their way':>9} {'layered':>8} {'peak':>6} {'lyr peak':>8} | {'desk':>6}")
        tot = defaultdict(float)
        for r in rows:
            cl, rp = r["claim"], r["replay"]
            f = lambda v: "-" if v is None else f"{v:.0f}"
            print(f"  {r['day']:<17} {f(cl['sent']):>5} {f(cl['wins']):>4} {f(cl['sl']):>3} {f(cl['pips']):>6} | {rp['calls']:>5} {rp['wins']:>4} {rp['sl']:>3} {rp['pips']:>9} {rp['layered']:>8} {rp['peak']:>6} {rp['layer_peak']:>8} | {rp['desk']:>6}")
            for k, v in (("claim", cl["pips"] or 0), ("their", rp["pips"]), ("layered", rp["layered"]), ("peak", rp["peak"]), ("lpeak", rp["layer_peak"]), ("desk", rp["desk"]), ("sent", cl["sent"] or 0), ("calls", rp["calls"]), ("cwins", cl["wins"] or 0), ("rwins", rp["wins"])):
                tot[k] += v
        print(f"  {'total':<17} {tot['sent']:>5.0f} {tot['cwins']:>4.0f} {'':>3} {tot['claim']:>6.0f} | {tot['calls']:>5.0f} {tot['rwins']:>4.0f} {'':>3} {tot['their']:>9.0f} {tot['layered']:>8.0f} {tot['peak']:>6.0f} {tot['lpeak']:>8.0f} | {tot['desk']:>6.0f}")
    if out_json:
        Path(out_json).write_text(json.dumps(report, ensure_ascii=False), encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
