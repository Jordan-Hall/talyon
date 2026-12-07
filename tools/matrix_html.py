"""Build the signal-matrix HTML report from a gd-config-fit --matrix run.

    python tools/matrix_html.py OUT.html \
        --scores data/audit/matrix-scores.json --fit data/audit/matrix-fit.txt \
        [--old data/audit/old-parser-matrix-scores.json] \
        [--scorecard data/audit/scorecard.txt --old-scorecard data/audit/old-parser-scorecard.txt] \
        [--era before=data/audit/matrix-rowans-before.json --era after=data/audit/matrix-rowans-after.json] \
        [--commit f557f14]

Every number is in pips of the first layer's lots (0.01 lots: 1 pip = $0.10 on
gold), spread paid on every fill, replayed tick by tick from the posting tick.
The page embeds every configuration for every channel, fold by fold, and does
its sorting and filtering in the browser.
"""

from __future__ import annotations

import argparse
import html
import json
import re
from pathlib import Path


def load_scores(path: str):
    rows = json.loads(Path(path).read_text(encoding="utf-8"))
    names = json.loads(Path(path + ".names.json").read_text(encoding="utf-8"))
    return rows, names


def compact(rows):
    """Per channel: per config, per fold [trades, wins, net, won, lost], rounded."""
    out = []
    for ch in rows:
        cfgs = []
        for folds in ch["folds"]:
            cfgs.append([[f["trades"], f["wins"], round(f["net"], 1), round(f["won"], 1), round(f["lost"], 1)] for f in folds])
        out.append({"name": ch["name"], "c": cfgs})
    return out


def totals(rows):
    """Per channel: per config [trades, wins, net, won, lost] over all folds."""
    out = {}
    for ch in rows:
        agg = []
        for folds in ch["folds"]:
            t = [0, 0, 0.0, 0.0, 0.0]
            for f in folds:
                t[0] += f["trades"]; t[1] += f["wins"]; t[2] += f["net"]; t[3] += f["won"]; t[4] += f["lost"]
            agg.append([t[0], t[1], round(t[2], 1), round(t[3], 1), round(t[4], 1)])
        out[ch["name"]] = agg
    return out


def walk_forward(fit_text: str):
    """The fit's own walk-forward block, per channel: chosen / now / best all."""
    out = {}
    block = fit_text.split("== walk-forward, each channel choosing its own", 1)
    if len(block) < 2:
        return out
    current = None
    line_re = re.compile(r"^\s+(chosen|now|best all)\s+(\d+) trades\s+(-?\d+) net\s+(\d+)% won.*?pf ([\d.]+)(?:\s+\((.*)\))?")
    for line in block[1].splitlines():
        if line.startswith("  ") and not line.startswith("    ") and line.strip() and "every channel" not in line:
            current = line.strip()
            out[current] = {}
            continue
        m = line_re.match(line)
        if m and current:
            kind, trades, net, won, pf, cfg = m.groups()
            out[current][kind] = {"trades": int(trades), "net": int(net), "won": int(won), "pf": float(pf), "cfg": cfg or ""}
        elif line.strip().startswith("picks") and current:
            out[current]["picks"] = line.strip()[len("picks"):].strip()
    return out


def fit_header(fit_text: str) -> str:
    return fit_text.splitlines()[0] if fit_text else ""


def scorecard(path: str | None):
    if not path or not Path(path).exists():
        return []
    out = []
    for line in Path(path).read_text(encoding="utf-8").splitlines()[1:]:
        m = re.match(r"^(.+?)\s{2,}(\d+)\s+(\d+)\s+(\S+)\s+(\S+)\s+(\S+)\s+([\d.]+)\s+(\d+)\s+(\d+)", line)
        if m:
            name, calls, filled, tp1, sl, tp1sl, tgts, tp1p, slp = m.groups()
            out.append({"name": name.strip(), "calls": int(calls), "filled": int(filled), "tp1": tp1, "sl": sl, "tp1sl": tp1sl,
                        "tgts": float(tgts), "tp1p": int(tp1p), "slp": int(slp)})
    return out


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--scores", required=True)
    ap.add_argument("--fit", required=True)
    ap.add_argument("--old")
    ap.add_argument("--scorecard")
    ap.add_argument("--old-scorecard")
    ap.add_argument("--era", action="append", default=[])
    ap.add_argument("--commit", default="")
    a = ap.parse_args()

    rows, names = load_scores(a.scores)
    fit_text = Path(a.fit).read_text(encoding="utf-8")
    data = {
        "names": names,
        "channels": compact(rows),
        "wf": walk_forward(fit_text),
        "header": fit_header(fit_text),
        "commit": a.commit,
        "old": totals(load_scores(a.old)[0]) if a.old and Path(a.old).exists() else {},
        "oldNames": load_scores(a.old)[1] if a.old and Path(a.old).exists() else [],
        "scorecard": scorecard(a.scorecard),
        "oldScorecard": scorecard(a.old_scorecard),
        "eras": {},
    }
    for spec in a.era:
        label, path = spec.split("=", 1)
        if Path(path).exists():
            era_rows, era_names = load_scores(path)
            data["eras"][label] = {"names": era_names, "totals": totals(era_rows)}

    template = Path(__file__).with_name("matrix_html_template.html").read_text(encoding="utf-8")
    payload = json.dumps(data, separators=(",", ":")).replace("</", "<\\/")
    Path(a.out).write_text(template.replace("/*DATA*/null", payload), encoding="utf-8")
    print(f"wrote {a.out}: {len(rows)} channels x {len(names)} configs, {Path(a.out).stat().st_size / 1e6:.1f} MB")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
