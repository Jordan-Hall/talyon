#!/usr/bin/env python3
"""Run Claude models on the sealed TradeLM adviser test: questions file only, tools off, one item per conversation.

System text and prompt are sent exactly as written and raw replies are saved for tools/tradelm_clean/score.py.
Claude Opus and Sonnet 5.6 cannot turn thinking off, so these runs think (level = --effort) while the on-device
models do not; the output records this. Finished items are kept, so an interrupted run can be restarted.

  python tools/tradebench/run_claude_adviser.py --questions test_questions.json --out-dir build/tradelm_clean/claude
"""
from __future__ import annotations

import argparse
import concurrent.futures as cf
import json
import pathlib
import tempfile
import threading

import run_claude_blind as rb


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--questions", required=True)
    ap.add_argument("--out-dir", required=True)
    ap.add_argument("--models", nargs="*", default=list(rb.MODELS), choices=list(rb.MODELS))
    ap.add_argument("--effort", default="high")
    ap.add_argument("--workers", type=int, default=2)
    a = ap.parse_args()
    doc = json.loads(pathlib.Path(a.questions).read_text(encoding="utf-8"))
    items = doc if isinstance(doc, list) else doc.get("items") or doc["questions"]
    common = "" if isinstance(doc, list) else doc.get("system", "")
    out_dir = pathlib.Path(a.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    lock = threading.Lock()
    done: dict[str, dict[str, str]] = {}
    for m in a.models:
        p = out_dir / f"{rb.MODELS[m][0]}.json"
        done[m] = json.loads(p.read_text(encoding="utf-8"))["outputs"] if p.exists() else {}

    def save(m: str) -> None:
        meta = {"model": m, "effort": a.effort, "thinking": "on", "batch": 1, "complete": len(done[m]) == len(items)}
        (out_dir / f"{rb.MODELS[m][0]}.json").write_text(
            json.dumps({"meta": meta, "outputs": done[m]}, ensure_ascii=False, indent=0), encoding="utf-8")

    def one(m: str, it: dict[str, str], cwd: str) -> None:
        r = rb.ask(m, it["prompt"], a.effort, cwd, it.get("system") or common or rb.SYSTEM)
        with lock:
            done[m][it["id"]] = r["result"]
            if len(done[m]) % 25 == 0:
                save(m)

    failed = 0
    with tempfile.TemporaryDirectory() as cwd, cf.ThreadPoolExecutor(a.workers) as ex:
        futs = {ex.submit(one, m, it, cwd): (m, it["id"]) for it in items for m in a.models if it["id"] not in done[m]}
        for f in cf.as_completed(futs):
            if f.exception():
                failed += 1
                print("FAILED", futs[f], str(f.exception())[:200], flush=True)
    for m in a.models:
        save(m)
        print(f"{rb.MODELS[m][0]}: {len(done[m])}/{len(items)}", flush=True)
    raise SystemExit(1 if failed else 0)


if __name__ == "__main__":
    main()
