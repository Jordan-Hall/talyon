"""Talyon training job, run on Kaggle by `tools/kaggle/pipeline/run.py push`.

run.py writes the CONFIG line below and pushes this file as a private Kaggle
script kernel. On Kaggle it:

  1. clones the public repo at CONFIG["ref"] and installs what the trainers need;
  2. links the private data dataset (1-minute tick caches, H1/D1/M5 bars) into
     the paths the trainers read;
  3. restores the last run's finished stages from the state dataset, so a run
     cut off by Kaggle's session limit carries on where it stopped;
  4. runs each stage still to do, newest checkpoint after every one, and stops
     starting new stages once CONFIG["hours"] have gone;
  5. leaves /kaggle/working/out/ with every model plus manifest.json, which
     `run.py fetch` downloads and `run.py publish` gates before the hub sees it.

Stages: markets (per-market 7-timeframe models with yearly walk-forward,
one process per CPU core), swing, scalp and trade_lm (NumPy, CPU), coach (optional small English coach LLM, GPU, GGUF).
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

CONFIG = {}  # replaced by run.py push

START = time.time()
WORK = Path("/kaggle/working")
INPUT = Path("/kaggle/input")
REPO = WORK / "talyon"
OUT = WORK / "out"
DONE = OUT / "done"
MANIFEST = OUT / "manifest.json"


def log(msg: str) -> None:
    print(f"[{(time.time() - START) / 3600:5.2f}h] {msg}", flush=True)


def sh(cmd: list[str] | str, cwd: Path | None = None, check: bool = True) -> int:
    log("$ " + (cmd if isinstance(cmd, str) else " ".join(cmd)))
    r = subprocess.run(cmd, cwd=cwd, shell=isinstance(cmd, str))
    if check and r.returncode != 0:
        raise RuntimeError(f"exit {r.returncode}")
    return r.returncode


def hours_left() -> float:
    return CONFIG.get("hours", 11.0) - (time.time() - START) / 3600


def find_input(slug: str) -> Path | None:
    """A dataset's mount: /kaggle/input/<slug>, or deeper on newer images
    (/kaggle/input/datasets/<user>/<slug>)."""
    for p in [INPUT / slug, *INPUT.glob(f"*/{slug}"), *INPUT.glob(f"*/*/{slug}")]:
        if p.is_dir():
            return p
    return None


def manifest() -> dict:
    if MANIFEST.exists():
        return json.loads(MANIFEST.read_text())
    return {"stages": {}}


def save_manifest(m: dict) -> None:
    m["config"] = CONFIG
    m["updated"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    MANIFEST.write_text(json.dumps(m, indent=2))


def setup() -> None:
    if not REPO.exists():
        sh(["git", "clone", "--depth", "1", "--branch", CONFIG.get("ref", "master"),
            CONFIG.get("repo", "https://github.com/Jordan-Hall/talyon.git"), str(REPO)])
    sh([sys.executable, "-m", "pip", "install", "-q", "numpy", "scikit-learn"])
    OUT.mkdir(parents=True, exist_ok=True)
    DONE.mkdir(parents=True, exist_ok=True)

    state = find_input(CONFIG.get("state_slug", "talyon-train-state"))
    if state is not None and (state / "out").is_dir():
        for p in (state / "out").rglob("*"):
            if p.is_file():
                dst = OUT / p.relative_to(state / "out")
                if not dst.exists():
                    dst.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copy2(p, dst)
        log(f"restored checkpoint: {sorted(x.name for x in DONE.iterdir())}")

    data = find_input(CONFIG.get("data_slug", "talyon-train-data"))
    if data is None:
        raise SystemExit("data dataset not attached (run.py upload, then push)")
    (REPO / "data").mkdir(exist_ok=True)
    bars = next((p.parent for p in data.rglob("*_h1_broker_time.csv")), None)
    if bars is not None:
        shutil.copytree(bars, REPO / "data" / "bars", dirs_exist_ok=True)
    for csv in data.rglob("*_m5.csv"):
        shutil.copy2(csv, REPO / "data" / csv.name)
    log(f"data from {data}: m1 in {m1_dir(data)}, bars in {bars}")


def m1_dir(data: Path) -> Path:
    """Where the 1-minute caches landed (a zipped folder may unpack one level deeper)."""
    hit = next(data.rglob("*.f64"), None)
    if hit is None:
        raise SystemExit(f"no .f64 caches under {data}")
    return hit.parent


def stage_markets() -> None:
    data = find_input(CONFIG.get("data_slug", "talyon-train-data"))
    cache = m1_dir(data)
    out = OUT / "markets"
    symbols = CONFIG.get("symbols") or sorted(p.stem for p in cache.glob("*.f64"))
    todo = [s for s in symbols if not (DONE / f"markets-{s}").exists()]
    # Each market is its own process writing its own file, so they train side by
    # side, one thread each: the same numbers as one by one, several times sooner.
    env = {**os.environ, "OMP_NUM_THREADS": "1", "OPENBLAS_NUM_THREADS": "1", "MKL_NUM_THREADS": "1"}

    def train(sym: str) -> str | None:
        """None when trained, else why not."""
        if hours_left() < 0.5:
            return "time budget reached"
        t0 = time.time()
        r = subprocess.run(
            [sys.executable, "tools/train_per_market_mtf.py", "--cache-dir", str(cache),
             "--out-dir", str(out), "--symbols", sym,
             "--walk-forward-from", str(CONFIG.get("walk_forward_from", 2021))],
            cwd=REPO, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        log(f"-- {sym}: exit {r.returncode} in {(time.time() - t0) / 60:.1f} min\n{r.stdout}")
        if r.returncode != 0:
            return f"exit {r.returncode}"
        (DONE / f"markets-{sym}").touch()
        return None

    workers = max(1, min(len(todo), os.cpu_count() or 1))
    log(f"{len(todo)} markets, {workers} at a time")
    with ThreadPoolExecutor(workers) as pool:
        left = {s: why for s, why in zip(todo, pool.map(train, todo)) if why}
    failed = {s: why for s, why in left.items() if why.startswith("exit")}
    if failed:
        raise RuntimeError(f"markets failed: {failed}")
    if left:
        log(f"for the next run: {sorted(left)}")
        return
    (DONE / "markets").touch()


def stage_global(profile: str) -> None:
    sh([sys.executable, "tools/train_gpu.py", profile], cwd=REPO)
    shutil.copy2(REPO / "data" / "models" / f"{profile}.json", OUT / f"{profile}.json")


def stage_trade_lm() -> None:
    sh([sys.executable, "tools/train_trade_lm.py"], cwd=REPO)
    shutil.copy2(REPO / "data" / "models" / "trade_lm.json", OUT / "trade_lm.json")


def stage_coach() -> None:
    base = {"smol": "HuggingFaceTB/SmolLM2-360M-Instruct",
            "qwen": "Qwen/Qwen2.5-1.5B-Instruct"}[CONFIG.get("coach", "smol")]
    sh([sys.executable, "-m", "pip", "install", "-q", "--upgrade",
        "transformers", "peft", "datasets", "accelerate"])
    coach = WORK / "english_coach"
    sh([sys.executable, "tools/kaggle/train_english_coach.py", "--base-model", base,
        "--output-dir", str(coach), "--epochs", str(CONFIG.get("coach_epochs", 6)),
        "--batch-size", "4"], cwd=REPO)
    llama = WORK / "llama.cpp"
    if not llama.exists():
        sh(["git", "clone", "--depth", "1", "https://github.com/ggml-org/llama.cpp", str(llama)])
    sh([sys.executable, "-m", "pip", "install", "-q", "-r",
        str(llama / "requirements" / "requirements-convert_hf_to_gguf.txt")])
    f16 = WORK / "talyon-coach-f16.gguf"
    sh([sys.executable, str(llama / "convert_hf_to_gguf.py"), str(coach / "merged_hf"),
        "--outfile", str(f16), "--outtype", "f16"])
    sh(f"cmake -S {llama} -B {llama}/build -DGGML_CUDA=OFF -DLLAMA_BUILD_TESTS=OFF "
       f"-DLLAMA_BUILD_EXAMPLES=OFF >/dev/null && cmake --build {llama}/build "
       f"--target llama-quantize -j4 >/dev/null")
    sh([str(llama / "build" / "bin" / "llama-quantize"), str(f16),
        str(OUT / "talyon-coach-q4_k_m.gguf"), "Q4_K_M"])
    f16.unlink(missing_ok=True)


STAGES = {
    "markets": stage_markets,
    "swing": lambda: stage_global("swing"),
    "scalp": lambda: stage_global("scalp"),
    "trade_lm": stage_trade_lm,
    "coach": stage_coach,
}


def main() -> None:
    setup()
    m = manifest()
    for name in CONFIG.get("stages", ["markets", "swing", "scalp", "trade_lm"]):
        if (DONE / name).exists():
            log(f"{name}: done in an earlier run")
            continue
        if hours_left() < 0.5:
            log(f"time budget reached; {name} and later stages wait for the next run")
            break
        t0 = time.time()
        log(f"== {name}")
        try:
            STAGES[name]()
        except Exception as e:  # keep the other stages and the checkpoint
            m["stages"][name] = {"ok": False, "error": str(e), "minutes": round((time.time() - t0) / 60, 1)}
            save_manifest(m)
            log(f"{name} failed: {e}")
            continue
        if name != "markets" or (DONE / "markets").exists():
            (DONE / name).touch()
        m["stages"][name] = {"ok": (DONE / name).exists(), "minutes": round((time.time() - t0) / 60, 1)}
        save_manifest(m)
    save_manifest(m)
    sh("ls -laR /kaggle/working/out | head -100", check=False)


if __name__ == "__main__":
    main()
