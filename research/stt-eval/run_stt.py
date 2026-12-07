"""Transcribe the clips with one model configuration; one process per configuration so the
peak memory (ru_maxrss) belongs to that model alone.

usage: run_stt.py <config> <models dir> <manifest.jsonl> <out dir> [every N]

configs: moonshine_v1, moonshine_v2, whisper, zip_greedy, zip_beam, zip_hot, zip70_beam, zip70_hot, fw_plain, fw_prompt
Writes hyp_<config>.jsonl and stats_<config>.json. Threads: 2 everywhere.
"""
import glob
import json
import os
import resource
import sys
import time

import numpy as np
import soundfile as sf

cfg, models, manifest, out = sys.argv[1:5]
every = int(sys.argv[5]) if len(sys.argv) > 5 else 1
T = 2
WORDS = ["XAUUSD", "gold", "pips", "lots", "nought", "stop loss", "take profit", "breakeven"]
PROMPT = "Trading commands: buy and sell gold, XAUUSD, nought point nought two lots, pips, stop loss, take profit, breakeven."


def one(pattern):
    hits = sorted(glob.glob(pattern, recursive=True))
    if not hits:
        raise SystemExit(f"no file matches {pattern}")
    return hits[0]


def build():
    import sherpa_onnx as so
    if cfg == "moonshine_v1":
        d = f"{models}/sherpa-onnx-moonshine-tiny-en-int8"
        return "off", so.OfflineRecognizer.from_moonshine(
            preprocessor=one(f"{d}/preprocess*.onnx"), encoder=one(f"{d}/encode*.onnx"),
            uncached_decoder=one(f"{d}/uncached_decode*.onnx"), cached_decoder=one(f"{d}/cached_decode*.onnx"),
            tokens=f"{d}/tokens.txt", num_threads=T)
    if cfg == "moonshine_v2":
        d = f"{models}/sherpa-onnx-moonshine-tiny-en-quantized-2026-02-27"
        print(sorted(os.listdir(d)))
        fn = getattr(so.OfflineRecognizer, "from_moonshine_v2", None)
        if fn is None:
            raise SystemExit("this sherpa-onnx has no from_moonshine_v2")
        import inspect
        print(inspect.signature(fn))
        return "off", fn(encoder=one(f"{d}/encoder*"), decoder=one(f"{d}/decoder*"), tokens=one(f"{d}/tokens*"), num_threads=T)
    if cfg == "whisper":
        d = f"{models}/sherpa-onnx-whisper-tiny.en"
        return "off", so.OfflineRecognizer.from_whisper(
            encoder=f"{d}/tiny.en-encoder.int8.onnx", decoder=f"{d}/tiny.en-decoder.int8.onnx",
            tokens=f"{d}/tiny.en-tokens.txt", language="en", task="transcribe", num_threads=T)
    if cfg.startswith("zip"):
        big = cfg.startswith("zip70")  # the larger 2023-06-26 streaming zipformer, for comparison
        d = f"{models}/sherpa-onnx-streaming-zipformer-en-" + ("2023-06-26" if big else "20M-2023-02-17")
        sfx = "-chunk-16-left-128" if big else ""
        kw = dict(tokens=f"{d}/tokens.txt", encoder=f"{d}/encoder-epoch-99-avg-1{sfx}.int8.onnx",
                  decoder=f"{d}/decoder-epoch-99-avg-1{sfx}.int8.onnx", joiner=f"{d}/joiner-epoch-99-avg-1{sfx}.int8.onnx",
                  num_threads=T, sample_rate=16000, feature_dim=80)
        mode = cfg.split("_")[1]
        if mode == "greedy":
            return "on", so.OnlineRecognizer.from_transducer(decoding_method="greedy_search", **kw)
        if mode == "beam":
            return "on", so.OnlineRecognizer.from_transducer(decoding_method="modified_beam_search", max_active_paths=4, **kw)
        toks = open(f"{d}/tokens.txt", encoding="utf8").read()
        upper = any(c.isupper() for c in toks)
        hw = [w.upper() if upper else w.lower() for w in WORDS]
        hwf = f"{out}/hotwords_{cfg}.txt"
        open(hwf, "w").write(chr(10).join(hw) + chr(10))
        # bpe.model is not in the 20M sherpa tarball; it comes from the model's icefall repo (same BPE).
        import sentencepiece as spm
        sp = spm.SentencePieceProcessor(model_file=f"{d}/bpe.model" if big else f"{models}/zip-bpe/bpe.model")
        vocab = f"{out}/bpe_{cfg}.vocab"
        with open(vocab, "w", encoding="utf8") as f:
            for i in range(sp.get_piece_size()):
                f.write(f"{sp.id_to_piece(i)}" + chr(9) + f"{sp.get_score(i)}" + chr(10))
        score = float(os.environ.get("HOTWORDS_SCORE", "2.0"))
        return "on", so.OnlineRecognizer.from_transducer(
            decoding_method="modified_beam_search", max_active_paths=4, hotwords_file=hwf, hotwords_score=score,
            modeling_unit="bpe", bpe_vocab=vocab, **kw)
    if cfg in ("fw_plain", "fw_prompt"):
        from faster_whisper import WhisperModel
        return "fw", WhisperModel("tiny.en", device="cpu", compute_type="int8", cpu_threads=T,
                                  download_root=f"{models}/faster-whisper")
    raise SystemExit("unknown config " + cfg)


t0 = time.perf_counter()
kind, rec = build()
load = time.perf_counter() - t0
clips = [json.loads(l) for l in open(manifest, encoding="utf8")][::every]
audio_s = comp = padded = 0.0
res = []
for c in clips:
    wav, sr = sf.read(f"{out}/wav/{c['clip']}.wav", dtype="float32")
    t = time.perf_counter()
    if kind == "off":
        s = rec.create_stream()
        s.accept_waveform(sr, wav)
        rec.decode_stream(s)
        hyp = s.result.text
    elif kind == "on":
        s = rec.create_stream()
        # a streaming model drops the first word when speech starts at sample 0: 1.0 s of lead-in (0.3 s was not enough)
        # silence (a push-to-talk recording has it anyway) and 1.0 s of tail (0.5 s clipped word endings).
        s.accept_waveform(sr, np.zeros(int(1.0 * sr), dtype=np.float32))
        s.accept_waveform(sr, wav)
        s.accept_waveform(sr, np.zeros(int(1.0 * sr), dtype=np.float32))
        s.input_finished()
        padded += 2.0
        while rec.is_ready(s):
            rec.decode_stream(s)
        hyp = rec.get_result(s)
        hyp = hyp if isinstance(hyp, str) else hyp.text
    else:
        segs, _ = rec.transcribe(wav, language="en", beam_size=1, condition_on_previous_text=False,
                                 initial_prompt=PROMPT if cfg == "fw_prompt" else None)
        hyp = " ".join(x.text for x in segs)
    comp += time.perf_counter() - t
    audio_s += len(wav) / sr
    res.append({"clip": c["clip"], "id": c["id"], "kind": c["kind"], "cond": c["cond"], "voice": c["voice"],
                "ref": c["text"], "hyp": hyp.strip(), "expected": c["expected"]})
rss = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1024
with open(f"{out}/hyp_{cfg}.jsonl", "w", encoding="utf8") as f:
    for r in res:
        f.write(json.dumps(r) + "\n")
stats = {"config": cfg, "clips": len(res), "audio_s": round(audio_s, 1), "compute_s": round(comp, 1),
         "rtf": round(comp / audio_s, 3), "rtf_padded": round(comp / (audio_s + padded), 3), "padded_s": round(padded, 1), "s_per_clip": round(comp / len(res), 3), "load_s": round(load, 1),
         "peak_rss_mb": round(rss)}
json.dump(stats, open(f"{out}/stats_{cfg}.json", "w"))
print(json.dumps(stats))
