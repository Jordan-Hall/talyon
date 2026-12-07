#!/usr/bin/env bash
# Runs ON the server, under the CI lock, started by deploy/android/stt_eval_on_server.sh.
# usage: run_remote.sh <work dir> <n commands> <n rules> <fw every> <time budget s>
# Everything heavy runs in Docker containers capped at 2 CPUs and 2 GB; containers are removed
# afterwards. Models stay under /opt/gold-desk/models/{stt,tts}.
set -uo pipefail
WORK="$1"; NCMD="$2"; NRULE="$3"; FWEVERY="$4"; BUDGET="$5"
MODELS=/opt/gold-desk/models
START=$(date +%s)
PREFIX="gd-stt-$(basename "$WORK")"
elapsed() { echo $(( $(date +%s) - START )); }
phase() { echo "[$(elapsed)s] $*"; }
trap 'sudo docker ps -aq --filter "name=$PREFIX" | xargs -r sudo docker rm -f >/dev/null 2>&1' EXIT

sudo mkdir -p $MODELS/stt $MODELS/tts && sudo chown -R "$(id -u):$(id -g)" $MODELS/stt $MODELS/tts

# Wait out an app build; never start on a nearly full disk.
while [ -n "$(sudo docker ps -q --filter name=gd-android-build)" ]; do sleep 20; done
# 8 GB free, as for the test runs; the disk swings with other jobs' builds, so wait up to 15 minutes for it.
for i in $(seq 1 45); do
  free=$(df --output=avail -B1G / | tail -1 | tr -d ' ')
  [ "$free" -ge 8 ] && break
  sleep 20
done
if [ "$free" -lt 8 ]; then echo "only ${free} GB free after 15 minutes: not starting"; exit 1; fi
START=$(date +%s)  # the time budget counts from here, not from the disk wait
phase "start, ${free} GB free"

PYIMG=python:3.11-slim
n=0
dpy() {  # python container: dpy <name> <command>
  n=$((n+1))
  sudo docker run --rm --name "$PREFIX-$1" --cpus 2 --memory 2g -v "$WORK":/work -v $MODELS:/models \
    -e PIP_CACHE_DIR=/models/stt/pip-cache -e HOME=/tmp -e HF_HOME=/models/stt/hf -e OMP_NUM_THREADS=2 $PYIMG bash -c "$2"
}
drust() {  # android-build image, for the Rust example
  sudo docker run --rm --name "$PREFIX-$1" --cpus 2 --memory 2g --entrypoint bash -v "$WORK":/work -v "$WORK/src":/src \
    -v gd-cargo-registry:/opt/cargo/registry -e CARGO_TARGET_DIR=/cargo-target-host -v gd-cargo-target-host:/cargo-target-host \
    -e CARGO_PROFILE_DEV_DEBUG=0 -e CARGO_INCREMENTAL=0 -e CARGO_BUILD_JOBS=2 gd-android-build -c "$2"
}

# 1. downloads (official sources; skipped when already there)
[ -n "${RESCORE:-}" ] || dpy fetch '
set -e
cd /models
python - <<PY
import os, tarfile, urllib.request
def get(url, dest):
    if os.path.exists(dest): return
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    print("fetching", url); urllib.request.urlretrieve(url, dest + ".part"); os.rename(dest + ".part", dest)
hf = "https://huggingface.co/n4ze3m/tiny-voca/resolve/main/"
for f in ["onnx/model.onnx", "LICENSE", "phonemizer/LICENSE.cmudict", "phonemizer/LICENSE.homograph-data", "phonemizer/align.json",
          "phonemizer/g2p.json", "phonemizer/g2p.npz", "phonemizer/homographs.json", "phonemizer/lexicon.json",
          "phonemizer/lexicon.tsv", "phonemizer/sources.json"]:
    get(hf + f, "tts/tiny-voca/" + f)
get("https://huggingface.co/desh2608/icefall-asr-librispeech-pruned-transducer-stateless7-streaming-small/resolve/main/data/lang_bpe_500/bpe.model", "stt/zip-bpe/bpe.model")
gh = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/"
for name in ["sherpa-onnx-moonshine-tiny-en-int8", "sherpa-onnx-moonshine-tiny-en-quantized-2026-02-27",
             "sherpa-onnx-whisper-tiny.en", "sherpa-onnx-streaming-zipformer-en-20M-2023-02-17", "sherpa-onnx-streaming-zipformer-en-2023-06-26"]:
    if os.path.isdir("stt/" + name): continue
    get(gh + name + ".tar.bz2", "stt/" + name + ".tar.bz2")
    tarfile.open("stt/" + name + ".tar.bz2").extractall("stt")
    os.remove("stt/" + name + ".tar.bz2")
PY
if [ ! -x /models/stt/venv/bin/python ]; then
  python -m venv /models/stt/venv
  /models/stt/venv/bin/pip install -q numpy onnxruntime soundfile scipy sentencepiece sherpa-onnx faster-whisper \
     https://github.com/n4ze3m/dizione/archive/refs/heads/main.zip
fi
/models/stt/venv/bin/pip list 2>/dev/null | grep -iE "^(sherpa-onnx|faster-whisper|onnxruntime|dizione) "
for d in /models/stt/sherpa-onnx-*/; do echo "$d: $(du -sh $d | cut -f1)"; ls -l $d | awk "{print \"   \", \$5, \$9}" | grep -E "onnx|ort|model" ; done
'
phase "downloads and python environment done"

PY=/models/stt/venv/bin/python
# RESCORE=1: the transcripts are already here (uploaded); only the reader step is run again.
# 2. synthesise
[ -n "${RESCORE:-}" ] || dpy synth "cd /work && $PY synth.py /models/tts/tiny-voca texts.jsonl /work $NCMD $NRULE"
phase "synthesis done"

# 3. the Rust example, built once; the oracle: the reader on the spoken text itself
drust build 'set -o pipefail; cd /src/transports/rust && cargo build -p gd-core --example assistant_eval 2>&1 | tail -5 && cp /cargo-target-host/debug/examples/assistant_eval /work/assistant_eval' || { echo BUILD FAILED; exit 1; }
phase "assistant_eval built"
python3 - <<PY
import json
with open("$WORK/oracle_in.jsonl", "w") as f:
    seen = set()
    for l in open("$WORK/manifest.jsonl"):
        c = json.loads(l)
        if c["kind"] == "cmd" and c["id"] not in seen:
            seen.add(c["id"]); f.write(json.dumps({"id": c["id"], "text": c["text"], "expected": c["expected"]}) + "\n")
PY
drust oracle "/work/assistant_eval /work/oracle_in.jsonl /work/oracle.jsonl"
phase "oracle done"

# 4. each model configuration, most important first; a configuration that would start after the
# budget is skipped and reported as such.
for cfg in $([ -n "${RESCORE:-}" ] || echo ${CONFIGS:-moonshine_v2 moonshine_v1 whisper zip_beam zip_hot fw_plain fw_prompt zip70_beam zip70_hot zip_greedy}); do
  if [ "$(elapsed)" -gt "$BUDGET" ]; then echo "SKIPPED $cfg (time budget)"; continue; fi
  every=1; case $cfg in fw_*|zip70_*|zip_greedy) every=$FWEVERY ;; esac
  dpy "stt-$cfg" "cd /work && $PY run_stt.py $cfg /models/stt /work/manifest.jsonl /work $every" || { echo "FAILED $cfg"; continue; }
  phase "$cfg done"
done
dpy score "cd /work && $PY score.py prep /work"
for f in "$WORK"/eval_*.jsonl; do
  c=$(basename "$f" .jsonl); c=${c#eval_}
  echo "== $c"; drust "eval-$c" "/work/assistant_eval /work/eval_$c.jsonl /work/res_$c.jsonl"
done
dpy report "cd /work && $PY score.py report /work | tee /work/report.txt"
phase "all done"
