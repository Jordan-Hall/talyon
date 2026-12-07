"""Review one trading day: what each channel called, what the desk did, what
the replay says it should have done, and what each channel says it made.

    python tools/day_review.py [DAY] [--root DIR] [--no-export] [--from-files]

DAY is YYYY-MM-DD, today in UTC when left out. --root is the checkout whose
state/ and data/ are used (default: the one this script is in). --from-files
reads only what an earlier run left in data/review/<day>/ (signals/,
live.json, replay.jsonl) and rebuilds the summaries and the report from them:
no ledger, no MT5, no replay.

Reads only: the desk's signal journal (state/gd-core/ledger.db, opened
read-only), MT5 history through the terminal on this machine, and the replay.
It never opens a Telegram client or session file: the channel messages come
from the journal the desk already wrote, so it is safe to run while the
watcher runs. Places nothing.

Writes data/review/<day>/:
  signals/<channel>.jsonl  the day's messages, final text, at their post time
  ticks.csv                the day's gold ticks (exported once)
  settings.json            the desk's live settings (transport stripped)
  live.json                the desk's positions that opened that day
  replay.jsonl             the replay's trades with the live settings
  read.jsonl               {"channel_id", "id", "read"}: how the desk reads
                           each message ("open" marks a call), from
                           read_all.exe beside the replay when it is built
  summary.json / .md       per channel: calls, replay, desk, the channel's claim
  compare.json             per channel: the channel's claim against desk and
                           replay, call by call, with the differences flagged
  report.html              the same comparison as one page for a phone

Without read.jsonl, a call is a message the replay traded or one with a stop
line and a target line.

Also read when present, never written:
  images.jsonl  results the channels posted only as images, transcribed, one
                JSON object per line:
                  {"channel_id": -100..., "channel": "Example Scalps",
                   "message_id": 1234, "at": "2026-09-25T20:15:00Z",
                   "text": "Signals Sent 6 / Winning 5 / SL 1 / Pips gained +320"}
                channel_id or channel (the name) picks the channel; at is ISO
                8601 UTC; message_id and at are optional. text is read the way
                a text post is: a daily summary counts as the channel's day
                result, a "+45 pips" or "TP2 hit" as a result post on the call
                it follows. Numeric fields sent, wins, sl, be, pips, when
                given, are taken over what the text says. Lines that do not
                parse are skipped with a warning; images of channels with no
                messages that day are listed on their own.
"""

from __future__ import annotations

import argparse
import collections
import datetime as dt
import html
import json
import re
import sqlite3
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import claims_check  # noqa: E402

REPLAY = Path.home() / ".cargo-target" / "release" / "examples" / "replay_day.exe"
READ_ALL = REPLAY.with_name("read_all.exe")  # how the desk reads each message
SERVER_OFFSET_S = 3 * 3600  # Vantage server time, UTC+3 in summer
PIP = 0.1


def ledger(root: Path) -> Path:
    return root / "state" / "gd-core" / "ledger.db"


def utc(s: float) -> str:
    return dt.datetime.fromtimestamp(s, dt.UTC).strftime("%H:%M")


def messages(db: Path, day: dt.datetime, out: Path) -> dict[int, list[dict]]:
    """The day's messages from the journal, each at its first post time with
    its last edit's text."""
    c = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
    lo, hi = int(day.timestamp() * 1000), int((day + dt.timedelta(days=1)).timestamp() * 1000)
    first, last = {}, {}
    for cid, mid, payload in c.execute(
            "select channel_id, message_id, payload from signal_journal where received_ms >= ? order by received_ms, revision",
            (lo - 86_400_000,)):
        p = json.loads(payload)
        if not lo <= p["at_ms"] < hi:
            continue
        first.setdefault((cid, mid), p)
        last[(cid, mid)] = p
    by = collections.defaultdict(list)
    for (cid, mid), p in last.items():
        by[cid].append({"channel_id": cid, "channel": p["channel"], "id": mid,
                        "date": dt.datetime.fromtimestamp(first[(cid, mid)]["at_ms"] / 1000, dt.UTC).isoformat(),
                        "reply_to": p.get("reply_to"), "text": p["text"], "voice": p.get("voice", False)})
    out.mkdir(parents=True, exist_ok=True)
    for cid, ms in by.items():
        ms.sort(key=lambda m: (m["date"], m["id"]))
        name = "".join(ch if ch.isalnum() else "_" for ch in ms[0]["channel"])
        with open(out / f"{cid}_{name}.jsonl", "w", encoding="utf-8") as f:
            for m in ms:
                f.write(json.dumps(m, ensure_ascii=False) + "\n")
    return by


def saved_messages(out: Path) -> dict[int, list[dict]]:
    """The messages an earlier run wrote to signals/."""
    by = collections.defaultdict(list)
    for p in sorted(out.glob("*.jsonl")):
        for line in p.read_text(encoding="utf-8").splitlines():
            if line.strip():
                m = json.loads(line)
                by[m["channel_id"]].append(m)
    for ms in by.values():
        ms.sort(key=lambda m: (m["date"], m["id"]))
    return by


def settings(db: Path, out: Path) -> None:
    c = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
    s = json.loads(c.execute("select value from kv where key='settings'").fetchone()[0])
    s["transport"] = {"kind": "sim"}
    out.write_text(json.dumps(s))


def export_ticks(root: Path, day: dt.datetime, out: Path) -> None:
    start = (day - dt.timedelta(hours=3)).strftime("%Y-%m-%dT%H:%M:%SZ")
    end = (day + dt.timedelta(days=1)).strftime("%Y-%m-%dT%H:%M:%SZ")
    subprocess.run([sys.executable, "-m", "src.harness.history_export", "--symbol", "XAUUSD", "--ticks",
                    "--start", start, "--end", end, "--output", str(out)], cwd=root, check=True,
                   stdout=subprocess.DEVNULL)


def live_trades(db: Path, day: dt.datetime) -> list[dict]:
    """The desk's gold positions that opened on the day, from MT5 history,
    each tied to its basket through the desk's ownership table.

    Only from a terminal that is already running: started unattended by the
    scheduled task, `initialize()` would otherwise launch one, next to the
    bridge and the live desk. With none running, the desk's side is left
    empty and the review says so."""
    running = subprocess.run(["tasklist", "/FI", "IMAGENAME eq terminal64.exe", "/NH"],
                             capture_output=True, text=True).stdout
    if "terminal64.exe" not in running.lower():
        print("no MT5 terminal running: the desk's trades are left out of this review", file=sys.stderr)
        return []
    import MetaTrader5 as mt5
    assert mt5.initialize()
    try:
        deals = mt5.history_deals_get(day - dt.timedelta(hours=6), day + dt.timedelta(days=2)) or []
    finally:
        mt5.shutdown()
    c = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
    own = {t: b for t, b in c.execute("select ticket, basket from signal_ownership")}
    lo, hi = day.timestamp(), (day + dt.timedelta(days=1)).timestamp()
    pos = collections.defaultdict(list)
    for d in deals:
        if d.symbol == "XAUUSD":
            pos[d.position_id].append(d)
    rows = []
    for pid, ds in pos.items():
        ins = [d for d in ds if d.entry == 0]
        outs = [d for d in ds if d.entry in (1, 3)]
        if not ins or not lo <= ins[0].time - SERVER_OFFSET_S < hi:
            continue
        side = 1 if ins[0].type == 0 else -1
        vol = sum(d.volume for d in ins)
        entry = sum(d.price * d.volume for d in ins) / vol
        exit_ = sum(d.price * d.volume for d in outs) / sum(d.volume for d in outs) if outs else None
        rows.append({"position": pid, "basket": own.get(pid) or own.get(ins[0].order), "comment": ins[0].comment,
                     "side": "buy" if side > 0 else "sell", "volume": vol, "entry": entry, "exit": exit_,
                     "pips": (exit_ - entry) * side / PIP if exit_ else None,
                     "money": sum(d.profit + d.commission + d.swap for d in ds),
                     "opened": ins[0].time - SERVER_OFFSET_S,
                     "closed": outs[-1].time - SERVER_OFFSET_S if outs else None,
                     "how": outs[-1].comment if outs else "open"})
    return sorted(rows, key=lambda r: r["opened"])


def desk_of(live: list[dict], cid: int) -> list[dict]:
    return [r for r in live if r["basket"] and r["basket"].rsplit("-", 2)[1] == str(abs(cid))]


# ---- the channel's own word against ours -----------------------------------

# "45 pips", "+320 pips today", "350+ pips", "-10 pips", "(150 Pips)"
SHOUT = re.compile(r"(?<![\d.])([+\-−]?\d+(?:\.\d+)?)\s*\+?\s*pips?\b", re.I)
TP_HIT = re.compile(r"\btp\s*(\d)\b[^\n]{0,20}?\b(hit|smashed|done|reached|secured|✅)", re.I)
PIP_GAP = 30.0  # pips between the channel's day and the replay's before it is flagged


def shout(text: str) -> dict | None:
    """A result post: the pips it gives and the targets it says were hit, or
    None when it gives neither."""
    pips = [claims_check.number(m.group(1)) for m in SHOUT.finditer(text)]
    pips = [p for p in pips if p is not None]
    tps = sorted({int(m.group(1)) for m in TP_HIT.finditer(text)})
    if not pips and not tps:
        return None
    best = max(pips) if pips and max(pips) > 0 else min(pips) if pips else None
    return {"pips": best, "tps": tps}


CALL_SL = re.compile(r"^\W*(?:stop\s*loss|s\.?\s?l(?:\.|\b))[^\n\d]*\d", re.I | re.M)
CALL_TP = re.compile(r"^\W*tp\s*\d?\b[^\n\d]*\d", re.I | re.M)


def looks_like_call(text: str) -> bool:
    """A new call, when there is no read.jsonl to say so: a stop line and a
    target line, each with a price."""
    return bool(CALL_SL.search(text) and CALL_TP.search(text))


def misread(c: dict) -> str | None:
    """Why a parsed daily summary cannot be what the channel meant."""
    sent, wins = c.get("sent"), c.get("wins")
    if sent is not None and wins is not None and wins > sent:
        return f"{wins:g} wins out of {sent:g} sent"
    parts = [c.get(k) or 0 for k in ("wins", "sl", "be")]
    if sent is not None and sum(parts) > sent:
        return f"wins+SL+BE {sum(parts):g} is more than {sent:g} sent"
    return None


def load_images(path: Path, by: dict[int, list[dict]]) -> tuple[dict[int, list[dict]], list[dict]]:
    """images.jsonl as {channel_id: [image]} and the ones no channel matched."""
    if not path.exists():
        return {}, []
    names = {ms[0]["channel"].strip().lower(): cid for cid, ms in by.items()}
    got, loose = collections.defaultdict(list), []
    for n, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip():
            continue
        try:
            im = json.loads(line)
            if not isinstance(im, dict):
                raise ValueError("not an object")
            cid = im.get("channel_id")
            cid = int(cid) if cid is not None else names.get(str(im.get("channel", "")).strip().lower())
            im["text"] = str(im.get("text") or "")
            if im.get("at"):
                im["at"] = dt.datetime.fromisoformat(str(im["at"]).replace("Z", "+00:00")).astimezone(dt.UTC).isoformat()
        except (ValueError, TypeError) as e:
            print(f"images.jsonl line {n} skipped: {e}", file=sys.stderr)
            continue
        (got[cid] if cid in by else loose).append(im)
    return got, loose


def image_claim(im: dict) -> dict | None:
    c = claims_check.recap(im["text"]) if im["text"] else None
    given = {k: float(im[k]) for k in ("sent", "wins", "sl", "be", "pips") if isinstance(im.get(k), (int, float))}
    if given:
        c = dict(c or {"sent": None, "wins": None, "sl": None, "be": None, "pips": None, "so_far": False}, **given)
    return c


def compare(ms: list[dict], trades: list[dict], desk: list[dict], calls: set[int] | None,
            images: list[dict]) -> dict:
    """One channel: its day summary and result posts against the replay and
    the desk, call by call, with what does not agree."""
    rep_by = collections.defaultdict(list)
    for t in trades:
        rep_by[t["message_id"]].append(t)
    is_call = (lambda m: m["id"] in calls) if calls is not None else (lambda m: m["id"] in rep_by or looks_like_call(m["text"]))

    recaps, posts = [], []
    for m in ms:
        c = claims_check.recap(m["text"])
        if c:
            recaps.append(dict(c, at=m["date"][11:16], id=m["id"], source="text", post=m["text"]))
    for im in images:
        c = image_claim(im)
        if c:
            recaps.append(dict(c, at=(im.get("at") or "")[11:16], id=im.get("message_id"), source="image",
                               post=im["text"]))
    recaps.sort(key=lambda c: c["at"])
    recap_ids = {c["id"] for c in recaps if c["source"] == "text"}

    # Result posts, each on the call it answers or else the last call before it.
    stream = [dict(m, source="text") for m in ms]
    stream += [{"id": im.get("message_id"), "date": im.get("at") or "", "reply_to": None, "text": im["text"],
                "source": "image"} for im in images if not image_claim(im)]
    stream.sort(key=lambda m: (m["date"], m["id"] or 0))
    order, per_call, last = [], {}, None
    today = {m["id"] for m in ms}
    for m in stream:
        if m["source"] == "text" and is_call(m):
            last = m["id"]
            order.append(m)
            per_call[m["id"]] = {"shouts": [], "tps": set()}
            continue
        if m["id"] in recap_ids:
            continue
        s = shout(m["text"])
        if not s:
            continue
        # A reply to a message from before the day is about an earlier call.
        reply = m.get("reply_to")
        on = reply if reply in per_call else None if reply is not None and reply not in today else last
        post = {"at": m["date"][11:16], "id": m["id"], "text": m["text"], "source": m["source"], **s}
        if on is None:
            posts.append(post)
            continue
        per_call[on]["shouts"].append(post)
        per_call[on]["tps"].update(s["tps"])

    rows = []
    for m in order:
        pc = per_call[m["id"]]
        pips = [p["pips"] for p in pc["shouts"] if p["pips"] is not None]
        said = max(pips) if pips and max(pips) > 0 else min(pips) if pips else None
        rt = rep_by.get(m["id"], [])
        rpips = round(sum(t["pips"] for t in rt), 1) if rt else None
        flag = None
        if (said is not None and said > 0 or pc["tps"]) and rpips is not None and rpips < 0:
            flag = "channel says profit, replay lost"
        elif said is not None and said < 0 and rpips is not None and rpips > 0:
            flag = "channel says loss, replay won"
        rows.append({"at": m["date"][11:16], "id": m["id"], "call": " · ".join([l.strip() for l in m["text"].splitlines() if l.strip()][:2])[:60],
                     "said_pips": said, "said_tps": sorted(pc["tps"]), "posts": len(pc["shouts"]),
                     "replay_pips": rpips, "replay_how": ", ".join(t["reason"] for t in rt) or None,
                     "flag": flag})

    replay = {"trades": len(trades), "wins": sum(t["pips"] > 0 for t in trades),
              "pips": round(sum(t["pips"] for t in trades), 1)}
    desk_ = {"trades": len(desk), "wins": sum((r["pips"] or 0) > 0 for r in desk),
             "pips": round(sum(r["pips"] or 0 for r in desk), 1), "money": round(sum(r["money"] for r in desk), 2)}
    final = [c for c in recaps if not c.get("so_far")]
    day = (final or recaps or [None])[-1]
    flags = []
    if day:
        why = misread(day)
        if why:
            flags.append(f"summary misread ({why}); its numbers are not compared")
        else:
            if day.get("pips") is not None and day["pips"] * replay["pips"] < 0:
                flags.append(f"sign differs: channel {day['pips']:+g} pips, replay {replay['pips']:+g}")
            elif day.get("pips") is not None and abs(day["pips"] - replay["pips"]) > PIP_GAP:
                flags.append(f"pips differ by {abs(day['pips'] - replay['pips']):.0f}: channel {day['pips']:+g}, replay {replay['pips']:+g}")
            if day.get("sent") is not None and day["sent"] != replay["trades"]:
                flags.append(f"channel counts {day['sent']:g} signals, replay traded {replay['trades']}")
            if day.get("wins") is not None and day["wins"] != replay["wins"]:
                flags.append(f"channel counts {day['wins']:g} wins, replay {replay['wins']}")
    lost = [r for r in rows if r["flag"]]
    if lost:
        flags.append(f"{len(lost)} call(s) where the channel's result posts and the replay disagree")
    if replay["trades"] and not desk_["trades"]:
        flags.append("desk took none of the replay's trades")
    elif desk_["trades"] and abs(desk_["pips"] - replay["pips"]) > PIP_GAP:
        flags.append(f"desk {desk_['pips']:+g} pips against replay {replay['pips']:+g}")
    return {"channel": ms[0]["channel"], "channel_id": ms[0]["channel_id"], "messages": len(ms),
            "day_claim": day, "other_claims": [c for c in recaps if c is not day],
            "calls": rows, "loose_posts": posts, "images": len(images),
            "replay": replay, "desk": desk_, "flags": flags}


# ---- report.html -----------------------------------------------------------

CSS = """
:root{--bg:#f7f7f5;--card:#fff;--ink:#1b1b1b;--dim:#666;--line:#e3e3e0;--bad:#b3261e;--badbg:#fdecea;--good:#1e7a3a;--acc:#8a6d00}
@media (prefers-color-scheme:dark){:root{--bg:#121212;--card:#1e1e1e;--ink:#eee;--dim:#aaa;--line:#333;--bad:#ff8a80;--badbg:#3a1d1b;--good:#7bd88f;--acc:#e6c35c}}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--ink);font:15px/1.45 system-ui,-apple-system,Segoe UI,Roboto,sans-serif}
main{max-width:720px;margin:0 auto;padding:12px 16px 40px}
h1{font-size:1.35rem;margin:.4rem 0}h2{font-size:1.1rem;margin:0 0 .4rem}
.card{background:var(--card);border:1px solid var(--line);border-radius:10px;padding:12px;margin:12px 0}
.dim{color:var(--dim);font-size:.85rem}
.scroll{overflow-x:auto;-webkit-overflow-scrolling:touch;max-width:100%}
table{border-collapse:collapse;width:100%;font-size:.9rem}
th,td{text-align:left;padding:5px 6px;border-bottom:1px solid var(--line);vertical-align:top;overflow-wrap:anywhere}
th{font-weight:600;color:var(--dim)}
td.n{text-align:right;white-space:nowrap;font-variant-numeric:tabular-nums}
.pos{color:var(--good)}.neg{color:var(--bad)}
ul.flags{margin:.4rem 0 0;padding:0;list-style:none}
ul.flags li{background:var(--badbg);color:var(--bad);border-radius:6px;padding:4px 8px;margin:4px 0}
.ok{color:var(--good)}
pre{white-space:pre-wrap;overflow-wrap:anywhere;font:inherit;font-size:.85rem;margin:.3rem 0;padding:6px 8px;border-left:3px solid var(--acc);background:var(--bg)}
details{margin-top:8px}summary{cursor:pointer;color:var(--acc)}
tr.bad td{background:var(--badbg)}
"""


DASH = '<td class="n dim">-</td>'
NONE = '<td class="n dim">no trades</td>'


def e(x) -> str:
    return html.escape("" if x is None else str(x))


def num(x, sign=True) -> str:
    if x is None:
        return DASH
    cls = "pos" if x > 0 else "neg" if x < 0 else ""
    return f'<td class="n {cls}">{x:+g}</td>' if sign else f'<td class="n">{x:g}</td>'


def claim_line(c: dict) -> str:
    bits = [f"{k} {c[k]:g}" for k in ("sent", "wins", "sl", "be") if c.get(k) is not None]
    return f"{c['at']} ({c['source']}{', so far' if c.get('so_far') else ''}): " + ", ".join(bits) + \
        (f", pips {c['pips']:+g}" if c.get("pips") is not None else "")


def channel_html(c: dict) -> str:
    d, r, k = c["desk"], c["replay"], c["day_claim"]
    ok = k and not misread(k)
    kv = (lambda f: k.get(f) if ok else None)
    no = NONE
    rows = [
        ("Signals / trades", num(kv("sent"), False) if ok else DASH,
         num(d["trades"], False) if d["trades"] else no, num(r["trades"], False) if r["trades"] else no),
        ("Wins", num(kv("wins"), False) if ok else DASH,
         num(d["wins"], False) if d["trades"] else no, num(r["wins"], False) if r["trades"] else no),
        ("Pips", num(kv("pips")), num(d["pips"]) if d["trades"] else no, num(r["pips"]) if r["trades"] else no),
        ("Money", DASH, f'<td class="n">£{d["money"]:,.2f}</td>' if d["trades"] else no,
         DASH),
    ]
    out = [f'<section class="card"><h2>{e(c["channel"])}</h2>',
           f'<div class="dim">{c["messages"]} messages, {len(c["calls"])} calls'
           + (f', {c["images"]} image(s)' if c["images"] else "") + "</div>",
           '<div class="scroll"><table><tr><th></th><th>Channel says</th><th>Desk</th><th>Replay</th></tr>']
    out += [f"<tr><th>{e(a)}</th>{b}{x}{y}</tr>" for a, b, x, y in rows]
    out.append("</table></div>")
    if k:
        out.append(f'<div class="dim">Their day: {e(claim_line(k))}</div><pre>{e(k["post"])}</pre>')
    else:
        out.append('<div class="dim">No daily summary posted; only result posts, shown per call below.</div>')
    for o in c["other_claims"]:
        out.append(f'<div class="dim">Also: {e(claim_line(o))}</div>')
    out.append('<ul class="flags">' + "".join(f"<li>{e(f)}</li>" for f in c["flags"]) + "</ul>" if c["flags"]
               else '<div class="ok">No differences flagged.</div>')
    if c["calls"]:
        said = [x["said_pips"] for x in c["calls"] if x["said_pips"] is not None]
        out.append(f'<details><summary>Call by call ({len(c["calls"])} calls'
                   + (f", {sum(said):+g} pips across them, not their day total" if said else "") + ")</summary>"
                   '<div class="dim">Channel: the best result it posted on the call. A post that replies to no '
                   "call counts on the latest call before it.</div>")
        out.append('<div class="scroll"><table><tr><th>Call</th><th>Channel</th><th>Replay</th></tr>')
        for x in c["calls"]:
            said_ = (f"{x['said_pips']:+g} pips" if x["said_pips"] is not None else "") + \
                    (f" TP{','.join(map(str, x['said_tps']))}" if x["said_tps"] else "")
            rep = f"{x['replay_pips']:+g} ({x['replay_how']})" if x["replay_pips"] is not None else "no replay trade"
            out.append(f'<tr class="{"bad" if x["flag"] else ""}"><td>{e(x["at"])} {e(x["call"])}'
                       + (f'<div class="neg">{e(x["flag"])}</div>' if x["flag"] else "")
                       + f'</td><td>{e(said_.strip() or "-")}</td><td>{e(rep)}</td></tr>')
        out.append("</table></div></details>")
    if c["loose_posts"]:
        out.append(f'<details><summary>Result posts on calls from before the day ({len(c["loose_posts"])})</summary>')
        out += [f'<pre>{e(p["at"])}{" (image)" if p["source"] == "image" else ""}\n{e(p["text"])}</pre>'
                for p in c["loose_posts"]]
        out.append("</details>")
    out.append("</section>")
    return "\n".join(out)


def report_html(day: str, comp: list[dict], loose: list[dict]) -> str:
    claimed = [c["day_claim"] for c in comp if c["day_claim"] and not misread(c["day_claim"])
               and c["day_claim"].get("pips") is not None]
    t = {"claim": sum(k["pips"] for k in claimed),
         "rt": sum(c["replay"]["trades"] for c in comp), "rw": sum(c["replay"]["wins"] for c in comp),
         "rp": round(sum(c["replay"]["pips"] for c in comp), 1),
         "dt": sum(c["desk"]["trades"] for c in comp), "dw": sum(c["desk"]["wins"] for c in comp),
         "dp": round(sum(c["desk"]["pips"] for c in comp), 1), "dm": sum(c["desk"]["money"] for c in comp)}
    flagged = sum(bool(c["flags"]) for c in comp)
    out = ['<!doctype html><html lang="en"><head><meta charset="utf-8">',
           '<meta name="viewport" content="width=device-width,initial-scale=1">',
           f"<title>Day review {e(day)}</title><style>{CSS}</style></head><body><main>",
           f"<h1>Day review {e(day)}</h1>",
           f'<div class="dim">Generated {dt.datetime.now(dt.UTC):%Y-%m-%d %H:%M} UTC. '
           f"Replay uses the desk's live settings. {flagged} of {len(comp)} channels flagged.</div>",
           '<section class="card"><h2>Day totals</h2><div class="scroll"><table>',
           "<tr><th></th><th>Channels say</th><th>Desk</th><th>Replay</th></tr>",
           f'<tr><th>Trades</th><td class="n dim">-</td>{num(t["dt"], False)}{num(t["rt"], False)}</tr>',
           f'<tr><th>Wins</th><td class="n dim">-</td>{num(t["dw"], False)}{num(t["rw"], False)}</tr>',
           f'<tr><th>Pips</th>{num(t["claim"]) if claimed else DASH}'
           f'{num(t["dp"]) if t["dt"] else NONE}{num(t["rp"])}</tr>',
           f'<tr><th>Money</th><td class="n dim">-</td><td class="n">£{t["dm"]:,.2f}</td><td class="n dim">-</td></tr>',
           "</table></div>",
           f'<div class="dim">Channels say: the daily summaries of {len(claimed)} channel(s) that posted one '
           "readable; the others are not in it.</div></section>"]
    out += [channel_html(c) for c in comp]
    if loose:
        out.append('<section class="card"><h2>Images for channels with no messages today</h2>')
        out += [f'<pre>{e(im.get("channel") or im.get("channel_id"))} {e(im.get("at"))}\n{e(im["text"])}</pre>'
                for im in loose]
        out.append("</section>")
    out.append("</main></body></html>")
    return "\n".join(out)


def main() -> int:
    a = argparse.ArgumentParser()
    a.add_argument("day", nargs="?", default=dt.datetime.now(dt.UTC).strftime("%Y-%m-%d"))
    a.add_argument("--root", type=Path, default=ROOT, help="checkout whose state/ and data/ are used")
    a.add_argument("--no-export", action="store_true")
    a.add_argument("--from-files", action="store_true",
                   help="rebuild the summaries and report from the day's files only (no ledger, MT5 or replay)")
    args = a.parse_args()
    day = dt.datetime.fromisoformat(args.day).replace(tzinfo=dt.UTC)
    out = args.root / "data" / "review" / args.day
    db = ledger(args.root)
    if args.from_files:
        by = saved_messages(out / "signals")
        live = json.loads((out / "live.json").read_text(encoding="utf-8")) if (out / "live.json").exists() else []
        rep = (out / "replay.jsonl").read_text(encoding="utf-8")
    else:
        by = messages(db, day, out / "signals")
        settings(db, out / "settings.json")
        ticks = out / "ticks.csv"
        if not ticks.exists() and not args.no_export:
            export_ticks(args.root, day, ticks)
        live = live_trades(db, day)
        (out / "live.json").write_text(json.dumps(live, indent=1))
        rep = subprocess.run([str(REPLAY), str(out / "signals"), str(ticks), str(out / "settings.json")],
                             capture_output=True, text=True, encoding="utf-8", check=True).stdout
        (out / "replay.jsonl").write_text(rep, encoding="utf-8")
        if READ_ALL.exists():
            got = subprocess.run([str(READ_ALL), str(out / "signals")], capture_output=True, text=True, encoding="utf-8")
            if got.returncode == 0:
                (out / "read.jsonl").write_text(got.stdout, encoding="utf-8")
            else:
                print(f"read_all failed ({got.returncode}); calls are guessed from their text", file=sys.stderr)
    replay = [json.loads(l) for l in rep.splitlines() if l.strip()]

    summary = []
    for cid, ms in sorted(by.items(), key=lambda kv: kv[1][0]["channel"]):
        name = ms[0]["channel"]
        trades = [r["trade"] for r in replay if r["channel_id"] == cid]
        desk = desk_of(live, cid)
        claims = [dict(claims_check.recap(m["text"]), at=m["date"][11:16], id=m["id"]) for m in ms if claims_check.recap(m["text"])]
        summary.append({
            "channel": name, "channel_id": cid, "messages": len(ms),
            "replay": {"trades": len(trades), "wins": sum(t["pips"] > 0 for t in trades),
                       "pips": round(sum(t["pips"] for t in trades), 1)},
            "desk": {"trades": len(desk), "wins": sum((r["pips"] or 0) > 0 for r in desk),
                     "pips": round(sum(r["pips"] or 0 for r in desk), 1), "money": round(sum(r["money"] for r in desk), 2)},
            "claims": claims,
        })
    (out / "summary.json").write_text(json.dumps(summary, indent=1, ensure_ascii=False), encoding="utf-8")
    lines = [f"# {args.day}", "", "| Channel | Messages | Replay trades | Replay won | Replay pips | Desk trades | Desk pips | Desk £ | Channel's own result |",
             "|---|---|---|---|---|---|---|---|---|"]
    for s in summary:
        claim = "; ".join(f"{c['at']} sent {c.get('sent')} won {c.get('wins')} pips {c.get('pips')}" for c in s["claims"]) or "no text summary"
        r, d = s["replay"], s["desk"]
        lines.append(f"| {s['channel']} | {s['messages']} | {r['trades']} | {r['wins']} | {r['pips']} | {d['trades']} | {d['pips']} | {d['money']} | {claim} |")
    (out / "summary.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
    print("\n".join(lines))

    calls = None
    if (out / "read.jsonl").exists():
        calls = collections.defaultdict(set)
        for l in (out / "read.jsonl").read_text(encoding="utf-8").splitlines():
            if l.strip() and (r := json.loads(l)).get("read") == "open":
                calls[r["channel_id"]].add(r["id"])
    images, loose = load_images(out / "images.jsonl", by)
    comp = [compare(ms, [r["trade"] for r in replay if r["channel_id"] == cid], desk_of(live, cid),
                    calls.get(cid, set()) if calls is not None else None, images.get(cid, []))
            for cid, ms in sorted(by.items(), key=lambda kv: kv[1][0]["channel"])]
    (out / "compare.json").write_text(json.dumps({"day": args.day, "channels": comp, "unmatched_images": loose},
                                                 indent=1, ensure_ascii=False, default=list), encoding="utf-8")
    (out / "report.html").write_text(report_html(args.day, comp, loose), encoding="utf-8")
    print()
    for c in comp:
        print(f"{c['channel']}: " + ("; ".join(c["flags"]) or "no differences flagged"))
    print(f"report: {out / 'report.html'}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
