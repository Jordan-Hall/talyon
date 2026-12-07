"""Scoring.  score.py prep <dir>   writes eval_<config>.jsonl (command clips: raw transcript + label)
           score.py report <dir> reads res_<config>.jsonl and oracle.jsonl, prints tables and writes results.json

Action match counts only commands whose own text the reader accepts (the oracle), so a miss is
the recogniser's, not the reader's. WER is on normalised words (see norm): digits are spelled out with one fixed
style, so a model that writes a four-digit price as "3940" can still be charged where the
spoken reference was "three nine four zero"; action match is the fairer measure.
"""
import collections
import glob
import json
import os
import re
import sys

d = sys.argv[2]


sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from make_texts import number_words  # noqa: E402


def norm(s):
    """Words only: lower case, no punctuation, digits spelled out ("0.02" is "zero point zero two"),
    "nought" and "zero" the same, "per cent" one word. Applied to reference and transcript alike."""
    s = s.lower().replace("-", " ").replace("per cent", "percent")
    s = re.sub(r"(?<=\d),(?=\d)", "", s)
    s = re.sub(r"[^a-z0-9. ]", " ", s)
    s = re.sub(r"(?<!\d)\.|\.(?!\d)", " ", s)
    out = []
    for tok in s.split():
        w = number_words(tok, 0) if re.search(r"\d", tok) else None
        out.extend((w or tok).split())
    return ["zero" if t == "nought" else t for t in out]


def edits(a, b):
    prev = list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        cur = [i]
        for j, y in enumerate(b, 1):
            cur.append(min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (x != y)))
        prev = cur
    return prev[-1]


def load(p):
    return [json.loads(l) for l in open(p, encoding="utf8")] if os.path.exists(p) else []


configs = sorted(os.path.basename(p)[4:-6] for p in glob.glob(f"{d}/hyp_*.jsonl"))

if sys.argv[1] == "prep":
    for c in configs:
        with open(f"{d}/eval_{c}.jsonl", "w", encoding="utf8") as f:
            for r in load(f"{d}/hyp_{c}.jsonl"):
                if r["kind"] == "cmd":
                    f.write(json.dumps({"id": r["clip"], "text": r["hyp"], "expected": r["expected"]}) + "\n")
    sys.exit(0)

oracle = {r["id"]: r["ok"] for r in load(f"{d}/oracle.jsonl")}
eligible = {i for i, ok in oracle.items() if ok}
pct = lambda x: round(100 * x[0] / x[1], 1) if x[1] else None
data = {}
for c in configs:
    data[c] = (load(f"{d}/hyp_{c}.jsonl"), {r["id"]: r["ok"] for r in load(f"{d}/res_{c}.jsonl")},
               json.load(open(f"{d}/stats_{c}.json")))
# The subset every configuration covers (the models run on every Nth clip): all of them are also
# scored on exactly those clips, so the rows can be compared.
subset = set.intersection(*[{r["clip"] for r in h} for h, _, _ in data.values()])


def score(hyps, ok, only=None):
    w = collections.defaultdict(lambda: [0, 0])
    m = collections.defaultdict(lambda: [0, 0])
    for r in hyps:
        if only is not None and r["clip"] not in only:
            continue
        err, n = edits(norm(r["ref"]), norm(r["hyp"])), len(norm(r["ref"]))
        for k in ("all", r["kind"], r["cond"]):
            w[k][0] += err
            w[k][1] += n
        if r["kind"] == "cmd" and r["id"] in eligible:
            for k in ("all", r["cond"], r["voice"]):
                m[k][0] += ok.get(r["clip"], False)
                m[k][1] += 1
    return {"wer": {k: pct(v) for k, v in w.items()}, "match": {k: pct(v) for k, v in m.items()}, "match_n": m["all"][1]}


results = {c: {**st, **score(h, ok), "cmd_clips": sum(1 for r in h if r["kind"] == "cmd"),
               "on_common_subset": score(h, ok, subset)} for c, (h, ok, st) in data.items()}
json.dump({"oracle_ok": len(eligible), "oracle_total": len(oracle), "common_subset_clips": len(subset), "configs": results},
          open(f"{d}/results.json", "w"), indent=1)
print(f"reader accepts its own text for {len(eligible)} of {len(oracle)} command texts")
g = lambda dct, k: dct.get(k, "-")
for title, pick in (("each configuration on the clips it ran", lambda r: r), (f"all configurations on the same {len(subset)} clips", lambda r: r["on_common_subset"])):
    print(f"-- {title}")
    print("config | clips | match n | WER all | WER cmd | WER rule | match all | clean | slow | fast | noise | F2 | M2 | RTF | RTF with pad | s/clip | load s | peak MB")
    for c, r in results.items():
        x = pick(r)
        print(f"{c} | {r['clips'] if pick(r) is r else len(subset)} | {x['match_n']} | {g(x['wer'],'all')} | {g(x['wer'],'cmd')} | {g(x['wer'],'rule')} | {g(x['match'],'all')} | "
              f"{g(x['match'],'clean')} | {g(x['match'],'slow')} | {g(x['match'],'fast')} | {g(x['match'],'noise')} | "
              f"{g(x['match'],'F2')} | {g(x['match'],'M2')} | {r['rtf']} | {r.get('rtf_padded', '-')} | {r['s_per_clip']} | {r['load_s']} | {r['peak_rss_mb']}")
