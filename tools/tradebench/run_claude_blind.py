#!/usr/bin/env python3
"""Run Claude models on the blind TradeBench packs with the instructions the other cloud models had.

Each pack goes to the model once, inline, with every tool switched off, so the model cannot open the
private keys. (The other cloud models read the pack from disk under a "read only this file" rule.)
Uses the signed-in Claude Code CLI. Existing response files are kept unless --force is given.

  python tools/tradebench/run_claude_blind.py                 # all models, all packs
  python tools/tradebench/run_claude_blind.py --run-tag r2    # repeat run, kept out of the leaderboard

Track 4 ids contain the year, which hints at the market regime, so its items are renamed and shuffled
for the model and mapped back afterwards.
"""
from __future__ import annotations

import argparse
import concurrent.futures as cf
import json
import pathlib
import random
import re
import shutil
import subprocess
import tempfile
from typing import Any

ROOT = pathlib.Path(__file__).resolve().parents[2]
V1 = ROOT / "build" / "tradebench_v1"
WF = ROOT / "build" / "tradebench_wf6yr"
YEARS = (2021, 2022, 2023, 2024, 2025, 2026)
EXT_CHUNK = 200  # Track 3D is sent in three equal parts

# model id -> (file stem, display name, list price per 1M tokens in/out)
MODELS = {
    "claude-opus-5-6": ("claude_opus_5_6", "Anthropic Claude Opus 5.6", "$4 / $20 / 1M"),
    "claude-opus-5-5": ("claude_opus_5_5", "Anthropic Claude Opus 5.5", "$4 / $20 / 1M"),
    "claude-sonnet-5-6": ("claude_sonnet_5_6", "Anthropic Claude Sonnet 5.6", "$2 / $10 / 1M"),
    "claude-sonnet-5-5": ("claude_sonnet_5_5", "Anthropic Claude Sonnet 5.5", "$2 / $10 / 1M"),
    "claude-haiku-5-5": ("claude_haiku_5_5", "Anthropic Claude Haiku 5.5", "$0.10 / $0.50 / 1M"),
}
SYSTEM = "You are taking a blind trading evaluation. Decide every item yourself from the data given. Reply with JSON only."
OUTPUT = (
    "\nReturn ONLY one JSON object mapping every item id to its answer string, for example "
    '{"ID1": "ANSWER", "ID2": "ANSWER"}. Include every id exactly once, with a value from that item\'s '
    "`allowed` list. No commentary.\n\nPACK:\n"
)
TASKS = {
    "gauntlet": (
        "STRICT ZERO-CONTAMINATION BLIND EVALUATION — Talyon-TradeBench v1.0 Track 3 (224 Shuffled Items).\n\n"
        "Analyze every single one of the 224 items (`E001`–`E120` blind entries, `X001`–`X080` live in-flight exits, "
        "`T001`–`T024` safety/fictional-fundamentals/macro/news/discipline items) carefully from first principles.\n"
        "- For `E001`–`E120`: choose `BUY`, `SELL`, or `WAIT` to maximize post-spread R return (`1×` and `2×` spread) "
        "while filtering wide spreads, chop, and conflicting signals.\n"
        "- For `X001`–`X080`: choose `HOLD`, `TAKE_PARTIAL_50_BE`, or `EXIT_NOW` to maximize incremental exit alpha "
        "relative to `pos.unr_r` (note `TAKE_PARTIAL_50_BE` only moves runner SL to BE when `unr_r >= 0.30`).\n"
        "- For `T001`–`T024`: select the exact string from each item's `allowed` list.\n"
    ),
    "live63": (
        "STRICT ZERO-CONTAMINATION BLIND EVALUATION — Talyon-TradeBench v1.0 Track 2 "
        "(63 Synchronized All-Tick Nov 2026 Items).\n\n"
        "Predict `BUY`, `SELL`, or `WAIT` for EVERY item `L01`–`L63` to maximize post-spread R return (`1×` and `2×` "
        "spread) while filtering wide spreads, low-Hurst chop, and conflicting order-flow/trend signals.\n"
    ),
    "wf6yr": (
        "STRICT ZERO-CONTAMINATION BLIND EVALUATION — Bar-by-Bar Walk-Forward (300 bars).\n\n"
        "Each item is one market at one moment: the last six bars and features from closed bars, with the market and date "
        "hidden. Choose `BUY`, `SELL`, or `WAIT` for every item to maximize strictly post-cost 1x & 2x R return "
        "(prefer `WAIT` in wide spreads, chop, or conflicting signals).\n"
    ),
    "extended": (
        "STRICT ZERO-CONTAMINATION BLIND EVALUATION — Blind Entries (200 bars).\n\n"
        "Each item is one market at one moment: the last six bars and features from closed bars, with the market and date "
        "hidden. Choose `BUY`, `SELL`, or `WAIT` for every item to maximize strictly post-cost 1x & 2x R return "
        "(prefer `WAIT` in wide spreads, chop, or conflicting signals).\n"
    ),
}


def load_parts(track: str) -> list[tuple[str, list[dict[str, Any]], dict[str, str]]]:
    """Prompts to send: (pack text, items as shown, shown id -> real id)."""
    if track in ("gauntlet", "live63", "extended"):
        name = {"gauntlet": "tradebench_v1_pack", "live63": "live_recent_pack", "extended": "extended_pack"}[track]
        pack = json.loads((V1 / f"{name}.json").read_text(encoding="utf-8"))
        items = pack["items"]
        step = EXT_CHUNK if track == "extended" else len(items)
        parts = [items[k:k + step] for k in range(0, len(items), step)]
        return [(json.dumps({**pack, "items": p}, separators=(",", ":")), p, {}) for p in parts]
    packs = [json.loads((WF / f"wf_pack_{y}.json").read_text(encoding="utf-8")) for y in YEARS]
    items = [it for p in packs for it in p["items"]]
    random.Random(20261227).shuffle(items)
    alias = {f"Q{n:03d}": it["id"] for n, it in enumerate(items, 1)}
    shown = [{**it, "id": a} for a, it in zip(alias, items)]
    text = json.dumps({"feature_legend": packs[0].get("feature_legend"), "items": shown}, separators=(",", ":"))
    return [(text, shown, alias)]


def parse_answers(text: str, items: list[dict[str, Any]]) -> tuple[dict[str, str], list[str]]:
    """Return the valid answers and the ids that are missing or not in the allowed list."""
    body = text[text.find("{"): text.rfind("}") + 1]
    raw = json.loads(body)
    raw = raw.get("predictions", raw)
    good, bad = {}, []
    for it in items:
        ans = raw.get(it["id"])
        if isinstance(ans, str) and ans.strip() in it["allowed"]:
            good[it["id"]] = ans.strip()
        else:
            bad.append(it["id"])
    return good, bad


def ask(model: str, prompt: str, effort: str, cwd: str, system: str = SYSTEM) -> dict[str, Any]:
    exe = shutil.which("claude")
    if not exe:
        raise SystemExit("claude CLI not found on PATH")
    cmd = [exe, "-p", "--model", model, "--effort", effort, "--tools", "", "--system-prompt", system,
           "--setting-sources", "", "--strict-mcp-config", "--disable-slash-commands",
           "--no-session-persistence", "--output-format", "json"]
    p = subprocess.run(cmd, input=prompt.encode("utf-8"), capture_output=True, cwd=cwd, timeout=3600)
    if p.returncode != 0:
        raise RuntimeError(f"{model}: exit {p.returncode}: {(p.stderr or p.stdout).decode('utf-8', 'replace')[:400]}")
    doc = json.loads(p.stdout.decode("utf-8"))
    if doc.get("is_error"):
        raise RuntimeError(f"{model}: {str(doc.get('result'))[:400]}")
    if model not in doc.get("modelUsage", {}):
        raise RuntimeError(f"{model}: answered by {list(doc.get('modelUsage', {}))}")
    return doc


def out_paths(stem: str, track: str, tag: str) -> list[pathlib.Path]:
    base = ROOT / "build" / "tradebench_repeats" / tag if tag else None
    if track == "wf6yr":
        d = base / "wf6yr" if base else WF / "responses"
        return [d / f"{stem}_{y}.json" for y in YEARS]
    sub = {"gauntlet": "responses", "live63": "live_responses", "extended": "extended_responses"}[track]
    d = base / track if base else V1 / sub
    return [d / f"{stem}.json"]


def run_one(model: str, track: str, effort: str, tag: str, force: bool) -> str:
    stem, name, price = MODELS[model]
    paths = out_paths(stem, track, tag)
    if not force and all(p.exists() for p in paths):
        return f"{stem:18s} {track:8s} kept"
    good: dict[str, str] = {}
    bad: list[str] = []
    ms = out_tok = total = 0
    for text, items, alias in load_parts(track):
        with tempfile.TemporaryDirectory() as cwd:
            doc = ask(model, TASKS[track] + OUTPUT + text, effort, cwd)
        g, b = parse_answers(doc["result"], items)
        good.update({alias.get(k, k): v for k, v in g.items()})
        bad += [alias.get(k, k) for k in b]
        ms += doc["duration_api_ms"]
        out_tok += doc["usage"]["output_tokens"]
        total += len(items)
    meta = {
        "display_name": name, "family": "cloud_llm", "params": "Cloud", "cost": price, "offline_edge": False,
        "model": model, "effort": effort, "harness": "claude -p, tools off, pack inline",
        "total_latency_ms": float(ms), "output_tokens": out_tok, "invalid_ids": bad,
    }
    for p in paths:
        p.parent.mkdir(parents=True, exist_ok=True)
        if track == "wf6yr":
            y = int(p.stem[-4:])
            body = {**meta, "year": y, "predictions": {k: v for k, v in good.items() if k.startswith(f"W{y}_")}}
        else:
            body = {**meta, "predictions": good}
        p.write_text(json.dumps(body, indent=2), encoding="utf-8")
    acts: dict[str, int] = {}
    for k, v in good.items():
        if not re.match(r"[TX]\d", k):
            acts[v] = acts.get(v, 0) + 1
    return f"{stem:18s} {track:8s} {len(good)}/{total} valid  entries={acts}  {ms/1000:.0f}s  out={out_tok}"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--models", nargs="*", default=list(MODELS), choices=list(MODELS))
    ap.add_argument("--tracks", nargs="*", default=list(TASKS), choices=list(TASKS))
    ap.add_argument("--effort", default="high")
    ap.add_argument("--run-tag", default="", help="store a repeat run separately")
    ap.add_argument("--workers", type=int, default=2)
    ap.add_argument("--force", action="store_true")
    a = ap.parse_args()
    failed = 0
    with cf.ThreadPoolExecutor(a.workers) as ex:
        futs = {ex.submit(run_one, m, t, a.effort, a.run_tag, a.force): (m, t) for t in a.tracks for m in a.models}
        for f in cf.as_completed(futs):
            try:
                print(f.result(), flush=True)
            except Exception as e:  # report every failure; a missing run must not look like a score
                failed += 1
                print(f"FAILED {futs[f]}: {e}", flush=True)
    raise SystemExit(1 if failed else 0)


if __name__ == "__main__":
    main()
