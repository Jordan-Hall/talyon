#!/usr/bin/env python3
"""Drive Talyon's training on Kaggle from this PC, end to end.

    python tools/kaggle/pipeline/run.py prepare   # tick archive -> 1-minute caches + bars, in build/kaggle/data
    python tools/kaggle/pipeline/run.py upload    # private Kaggle dataset <you>/talyon-train-data (new version)
    python tools/kaggle/pipeline/run.py push      # private GPU script kernel <you>/talyon-train, starts a run
    python tools/kaggle/pipeline/run.py status
    python tools/kaggle/pipeline/run.py fetch     # run output -> build/kaggle/output
    python tools/kaggle/pipeline/run.py resume    # fetch, save it as the checkpoint dataset, push again
    python tools/kaggle/pipeline/run.py gate      # pass/fail table for what was fetched
    python tools/kaggle/pipeline/run.py publish   # gated copy to the hub's models dir (backup first)

Needs `pip install kaggle` (>= 1.8) and a token: ~/.kaggle/access_token
(Kaggle -> Settings -> API Tokens), kaggle.json, or KAGGLE_USERNAME / KAGGLE_KEY. A Kaggle session ends after about 12 hours;
`resume` carries a long run ("pretraining days") on across sessions: every
finished stage, and every finished market inside the markets stage, is kept.

push options:
  --stages markets swing scalp trade_lm coach   (default: all but coach)
  --coach smol|qwen        coach base model (SmolLM2-360M ~250 MB, Qwen2.5-1.5B ~950 MB on device)
  --hours 11               stop starting stages after this long (Kaggle's limit is 12)
  --cpu                    never ask for a GPU (only the coach stage asks for one by default)
  --accelerator NAME       Kaggle machine shape, for paid or bigger GPUs (e.g. NvidiaTeslaT4, NvidiaL4)
  --ref master             git ref of the public repo the kernel clones

Nothing reaches users until `publish`: market models always go up (one that
fails the evidence gate only ever answers WAIT, which is safer than falling
back to the general model), a global swing/scalp model replaces the live one
only if it passes the gate, and the hub's models dir is backed up first.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
BUILD = ROOT / "build" / "kaggle"
DATA = BUILD / "data"
STATE = BUILD / "state"
KERNEL = BUILD / "kernel"
OUTPUT = BUILD / "output"
DATA_SLUG = "talyon-train-data"
STATE_SLUG = "talyon-train-state"
KERNEL_SLUG = "talyon-train"
MARKETS = ["XAUUSD", "NAS100", "SPX500", "GER40", "EURUSD", "GBPUSD",
           "USDJPY", "USDCAD", "AUDUSD", "EURJPY", "GBPJPY"]
HUB = os.environ.get("TALYON_SERVER", "ubuntu@40.160.141.82")
HUB_MODELS = os.environ.get("TALYON_HUB_MODELS", "/opt/gd-hub/data/models")

sys.path.insert(0, str(ROOT / "tools"))


def run(cmd: list[str], check: bool = True, capture: bool = False) -> subprocess.CompletedProcess:
    print("$ " + " ".join(cmd), flush=True)
    return subprocess.run(cmd, check=check, text=True, capture_output=capture)


def kaggle(*args: str, check: bool = True, capture: bool = False) -> subprocess.CompletedProcess:
    exe = shutil.which("kaggle")
    cmd = [exe] if exe else [sys.executable, "-m", "kaggle"]
    return run(cmd + list(args), check=check, capture=capture)


def username() -> str:
    if os.environ.get("KAGGLE_USERNAME"):
        return os.environ["KAGGLE_USERNAME"]
    for p in [Path.home() / ".kaggle" / "kaggle.json",
              Path(os.environ.get("KAGGLE_CONFIG_DIR", "")) / "kaggle.json"]:
        if p.is_file():
            return json.loads(p.read_text())["username"]
    # Newer access tokens (~/.kaggle/access_token) carry no username; the CLI resolves it.
    view = kaggle("config", "view", check=False, capture=True)
    for line in (view.stdout or "").splitlines():
        if line.strip().startswith("- username:"):
            name = line.split(":", 1)[1].strip()
            if name and name != "None":
                os.environ["KAGGLE_USERNAME"] = name
                return name
    raise SystemExit("no Kaggle token: put kaggle.json in ~/.kaggle (Kaggle -> Settings -> API)")


def ticks_exe() -> Path:
    target = Path(os.environ.get("CARGO_TARGET_DIR", Path.home() / ".cargo-target"))
    for p in [target / "release" / "talyon-ticks.exe", target / "release" / "talyon-ticks",
              ROOT / "target" / "release" / "talyon-ticks.exe", ROOT / "target" / "release" / "talyon-ticks"]:
        if p.exists():
            return p
    raise SystemExit("build it first: cargo build --release -p talyon-core --bin talyon-ticks")


def write_dataset_meta(folder: Path, slug: str, title: str) -> None:
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "dataset-metadata.json").write_text(json.dumps({
        "title": title, "id": f"{username()}/{slug}", "licenses": [{"name": "other"}],
    }, indent=2))


def cmd_prepare(a) -> None:
    exe = ticks_exe()
    m1 = DATA / "m1"
    m1.mkdir(parents=True, exist_ok=True)
    for sym in a.symbols:
        out = m1 / f"{sym}.f64"
        if out.exists() and not a.force:
            print(f"{sym}: kept {out.stat().st_size / 1e6:.0f} MB (--force to rebuild)")
            continue
        args = [str(exe), "export-m1", "--store", str(a.archive), "--symbol", sym, "--out", str(out)]
        if a.since:
            args += ["--from", a.since]
        run(args)
        if out.exists() and out.stat().st_size == 0:
            out.unlink()
            print(f"{sym}: no ticks in {a.archive / sym} - skipped (import its tick history first)")
    bars = ROOT / "data" / "bars"
    if bars.is_dir():
        shutil.copytree(bars, DATA / "bars", dirs_exist_ok=True)
    for csv in (ROOT / "data").glob("*_m5.csv"):
        shutil.copy2(csv, DATA / csv.name)
    total = sum(p.stat().st_size for p in DATA.rglob("*") if p.is_file())
    print(f"dataset ready in {DATA} ({total / 1e9:.2f} GB)")


def cmd_upload(a) -> None:
    write_dataset_meta(DATA, DATA_SLUG, "Talyon training data")
    exists = kaggle("datasets", "status", f"{username()}/{DATA_SLUG}", check=False, capture=True)
    if exists.returncode == 0 and "ready" in (exists.stdout or "").lower():
        kaggle("datasets", "version", "-p", str(DATA), "-m", a.message, "-r", "zip")
    else:
        kaggle("datasets", "create", "-p", str(DATA), "-r", "zip")


def cmd_push(a) -> None:
    user = username()
    KERNEL.mkdir(parents=True, exist_ok=True)
    config = {
        "ref": a.ref, "stages": a.stages, "coach": a.coach, "hours": a.hours,
        "walk_forward_from": a.walk_forward_from, "symbols": a.symbols,
        "data_slug": DATA_SLUG, "state_slug": STATE_SLUG,
    }
    src = (Path(__file__).parent / "kernel.py").read_text(encoding="utf-8")
    src = src.replace("CONFIG = {}  # replaced by run.py push", "CONFIG = " + repr(config), 1)
    (KERNEL / "kernel.py").write_text(src, encoding="utf-8")
    sources = [f"{user}/{DATA_SLUG}"]
    if a.with_state:
        sources.append(f"{user}/{STATE_SLUG}")
    meta = {
        "id": f"{user}/{KERNEL_SLUG}", "title": KERNEL_SLUG, "code_file": "kernel.py",
        "language": "python", "kernel_type": "script", "is_private": True,
        # Only the coach trains on a GPU; the rest is NumPy, and a GPU
        # session would spend the weekly quota on nothing.
        "enable_gpu": not a.cpu and (bool(a.accelerator) or "coach" in a.stages), "enable_internet": True,
        "dataset_sources": sources, "competition_sources": [], "kernel_sources": [],
    }
    if a.accelerator:
        meta["machine_shape"] = a.accelerator
    (KERNEL / "kernel-metadata.json").write_text(json.dumps(meta, indent=2))
    r = kaggle("kernels", "push", "-p", str(KERNEL), capture=True)
    print((r.stdout or "") + (r.stderr or ""))
    if "error" in ((r.stdout or "") + (r.stderr or "")).lower():
        raise SystemExit("Kaggle refused the push (see above). With GPU sessions busy, --cpu still runs the markets stage.")
    print(f"started https://www.kaggle.com/code/{user}/{KERNEL_SLUG}")


def cmd_status(a) -> None:
    kaggle("kernels", "status", f"{username()}/{KERNEL_SLUG}")


def cmd_fetch(a) -> None:
    if OUTPUT.exists():
        shutil.rmtree(OUTPUT)
    OUTPUT.mkdir(parents=True)
    kaggle("kernels", "output", f"{username()}/{KERNEL_SLUG}", "-p", str(OUTPUT))
    man = OUTPUT / "out" / "manifest.json"
    if man.exists():
        print(man.read_text())


def cmd_resume(a) -> None:
    cmd_fetch(a)
    if STATE.exists():
        shutil.rmtree(STATE)
    shutil.copytree(OUTPUT / "out", STATE / "out")
    write_dataset_meta(STATE, STATE_SLUG, "Talyon training checkpoint")
    exists = kaggle("datasets", "status", f"{username()}/{STATE_SLUG}", check=False, capture=True)
    if exists.returncode == 0 and "ready" in (exists.stdout or "").lower():
        kaggle("datasets", "version", "-p", str(STATE), "-m", "checkpoint", "-r", "zip")
    else:
        kaggle("datasets", "create", "-p", str(STATE), "-r", "zip")
    print("waiting for the checkpoint dataset to be ready...")
    for _ in range(60):
        s = kaggle("datasets", "status", f"{username()}/{STATE_SLUG}", check=False, capture=True)
        if "ready" in (s.stdout or "").lower():
            break
        time.sleep(10)
    a.with_state = True
    cmd_push(a)


def gate_rows(out: Path) -> list[tuple[str, bool, str]]:
    from train_per_market_mtf import gate  # same rule as talyon-core's evidence_gate

    rows = []
    for p in sorted((out / "markets").glob("*.json")):
        m = json.loads(p.read_text())
        ok, why = gate(m.get("unseen_calls", 0), m.get("unseen_pf", 0.0), m.get("unseen_net_r", 0.0),
                       m.get("unseen_months_pos", []), (m.get("walk_forward") or {}).get("folds"))
        rows.append((f"markets/{p.name}", ok, why))
    for prof in ("swing", "scalp"):
        p = out / f"{prof}.json"
        if p.exists():
            m = json.loads(p.read_text())
            folds = (m.get("walk_forward") or {}).get("folds")
            ok, why = gate(m.get("holdout_calls", 0), m.get("holdout_pf", 0.0), m.get("holdout_net_r", 0.0), [], folds)
            if ok and not folds:
                # One lucky stretch passed swing.json while year by year it lost.
                ok, why = False, "no yearly results: run tools/walk_forward_swing.py --attach on it first"
            if ok and not (0 < m.get("holdout_logloss", 0) < m.get("baseline_logloss", 0)):
                ok, why = False, "predicts no better than base rates"
            rows.append((p.name, ok, why))
    return rows


def cmd_gate(a) -> None:
    out = Path(a.out)
    for name, ok, why in gate_rows(out):
        print(f"{'PASS' if ok else 'FAIL'}  {name:<22} {why}")


def cmd_publish(a) -> None:
    out = Path(a.out)
    rows = gate_rows(out)
    send: list[Path] = []
    for name, ok, why in rows:
        print(f"{'PASS' if ok else 'FAIL'}  {name:<22} {why}")
        if name.startswith("markets/") or ok:
            send.append(out / name)
    for extra in ["trade_lm.json"] + (["talyon-coach-q4_k_m.gguf"] if a.coach else []):
        if (out / extra).exists():
            send.append(out / extra)
    if not send:
        raise SystemExit("nothing to publish")
    print("\nwill publish: " + ", ".join(str(p.relative_to(out)) for p in send))
    if not a.yes:
        raise SystemExit("dry run: add --yes to copy these to the hub")
    stamp = time.strftime("%Y%m%d-%H%M%S")
    stage = f"/tmp/talyon-models-{stamp}"
    run(["ssh", HUB, f"mkdir -p {stage}/markets && sudo cp -a {HUB_MODELS} {HUB_MODELS}.bak-{stamp}"])
    for p in send:
        rel = p.relative_to(out).as_posix()
        run(["scp", "-q", str(p), f"{HUB}:{stage}/{rel}"])
    run(["ssh", HUB, f"sudo cp -r {stage}/. {HUB_MODELS}/ && sudo chown -R 10001:10001 {HUB_MODELS} "
                     f"&& rm -rf {stage} && ls -la {HUB_MODELS} {HUB_MODELS}/markets"])
    print(f"published; previous models kept in {HUB_MODELS}.bak-{stamp}")


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("prepare")
    p.add_argument("--archive", type=Path, default=Path.home() / "tick-archive")
    p.add_argument("--symbols", nargs="*", default=MARKETS)
    p.add_argument("--since", default="2019-01-01", help="first broker day to export (YYYY-MM-DD)")
    p.add_argument("--force", action="store_true")
    p = sub.add_parser("upload")
    p.add_argument("--message", default="data refresh")
    for name in ("push", "resume"):
        p = sub.add_parser(name)
        p.add_argument("--stages", nargs="*", default=["markets", "swing", "scalp", "trade_lm"])
        p.add_argument("--coach", choices=["smol", "qwen"], default="smol")
        p.add_argument("--hours", type=float, default=11.0)
        p.add_argument("--cpu", action="store_true")
        p.add_argument("--accelerator", default=None)
        p.add_argument("--ref", default="master")
        p.add_argument("--walk-forward-from", type=int, default=2021)
        p.add_argument("--symbols", nargs="*", default=None)
        p.add_argument("--with-state", action="store_true", help="attach the checkpoint dataset")
    sub.add_parser("status")
    sub.add_parser("fetch")
    for name in ("gate", "publish"):
        p = sub.add_parser(name)
        p.add_argument("--out", default=str(OUTPUT / "out"))
        p.add_argument("--coach", action="store_true", help="also publish the coach GGUF")
        p.add_argument("--yes", action="store_true")
    a = ap.parse_args()
    {"prepare": cmd_prepare, "upload": cmd_upload, "push": cmd_push, "status": cmd_status,
     "fetch": cmd_fetch, "resume": cmd_resume, "gate": cmd_gate, "publish": cmd_publish}[a.cmd](a)


if __name__ == "__main__":
    main()
