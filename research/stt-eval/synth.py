"""Synthesise the test clips with tiny-voca (Apache-2.0), 16 kHz mono wav.

usage: synth.py <tts model dir> <texts.jsonl> <out dir> <n commands> <n rules>

Per text: both voices clean (F2, M2) at speed 1.0; one variant at speed 0.9 or 1.15 (alternating,
voice alternating); one noisy clip (pink-ish noise plus mains hum at about 20 dB SNR, speed 1.0).
The manifest lists the clips with the clean ones first.
"""
import json
import os
import sys

import numpy as np
import onnxruntime as ort
import soundfile as sf
from scipy.signal import resample_poly

tts_dir, texts_path, out, ncmd, nrule = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4]), int(sys.argv[5])
os.environ["DIZIONE_DATA"] = f"{tts_dir}/phonemizer"
import dizione  # noqa: E402

rows = [json.loads(l) for l in open(texts_path, encoding="utf8")]
cmds = [r for r in rows if r["kind"] == "cmd"][:ncmd]
rules = [r for r in rows if r["kind"] == "rule"][:nrule]
rows = cmds + rules

so = ort.SessionOptions()
so.intra_op_num_threads = 2
sess = ort.InferenceSession(f"{tts_dir}/onnx/model.onnx", so, providers=["CPUExecutionProvider"])
one = lambda v: np.array([v], dtype=np.float32)
rng = np.random.default_rng(7)
os.makedirs(f"{out}/wav", exist_ok=True)


def say(text, voice, speed):
    ph = dizione.phonemize(text)
    audio, _ = sess.run(None, {
        "tokens": np.array([ph.ids], dtype=np.int64),
        "stress": np.array([ph.stress], dtype=np.int64),
        "voice": np.array([voice], dtype=np.int64),
        "speed": one(speed), "pitch_shift": one(0.0), "pitch_range": one(1.0)})
    a = resample_poly(audio[0].astype(np.float64), 2, 3)  # 24 kHz to 16 kHz
    return (a / max(1e-6, np.abs(a).max()) * 0.8).astype(np.float32)


def noisy(a):
    n = len(a)
    white = rng.standard_normal(n)
    spec = np.fft.rfft(white)
    spec /= np.sqrt(np.maximum(np.arange(len(spec)), 1))  # 1/f amplitude: pink
    pink = np.fft.irfft(spec, n)
    t = np.arange(n) / 16000
    hum = np.sin(2 * np.pi * 50 * t) * 0.5 + np.sin(2 * np.pi * 150 * t) * 0.2
    bed = pink / pink.std() + hum / hum.std() * 0.5
    sig = np.sqrt(np.mean(a ** 2))
    bed = bed / bed.std() * sig / (10 ** (20 / 20))  # 20 dB below the speech
    return np.clip(a + bed, -1, 1).astype(np.float32)


clips = []
VOICES = ["F2", "M2"]


def add(r, voice, speed, cond, noise=False):
    a = say(r["text"], voice, speed)
    if noise:
        a = noisy(a)
    cid = f"{r['id']}_{VOICES[voice]}_{cond}"
    sf.write(f"{out}/wav/{cid}.wav", a, 16000, subtype="PCM_16")
    clips.append({"clip": cid, "id": r["id"], "kind": r["kind"], "text": r["text"], "expected": r["expected"],
                  "voice": VOICES[voice], "cond": cond, "seconds": len(a) / 16000})


for r in rows:
    for v in (0, 1):
        add(r, v, 1.0, "clean")
for i, r in enumerate(rows):
    add(r, i % 2, 0.9 if (i // 2) % 2 == 0 else 1.15, "slow" if (i // 2) % 2 == 0 else "fast")
for i, r in enumerate(rows):
    add(r, (i + 1) % 2, 1.0, "noise", noise=True)

with open(f"{out}/manifest.jsonl", "w", encoding="utf8") as f:
    for c in clips:
        f.write(json.dumps(c) + "\n")
tot = sum(c["seconds"] for c in clips)
print(f"{len(clips)} clips, {tot:.0f} s of audio ({tot / len(clips):.1f} s each)")
