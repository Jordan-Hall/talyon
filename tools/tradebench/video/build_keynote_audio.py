#!/usr/bin/env python3
"""Generate studio-grade neural voiceover + warm OpenAI/Anthropic-style ambient keynote music bed
for the Talyon-TradeBench v1.0 1080p Announcement Video.

Outputs:
  build/tradebench_v1/video/audio_manifest.json   (exact millisecond timing of all 6 scenes)
  build/tradebench_v1/video/master_audio.wav      (48kHz stereo master: narration + ducked ambient bed)
"""
from __future__ import annotations

import asyncio
import json
import math
import pathlib
import subprocess
import wave

import edge_tts
import imageio_ffmpeg
import numpy as np
from scipy.signal import butter, filtfilt

ROOT = pathlib.Path(__file__).resolve().parents[3]
OUT_DIR = ROOT / "build" / "tradebench_v1" / "video"
FFMPEG = imageio_ffmpeg.get_ffmpeg_exe()

# Calm, authoritative research-lab narrator (DeepMind / Anthropic keynote style)
VOICE = "en-GB-RyanNeural"
RATE = "-1%"

SCENES = [
    (
        "s1_problem",
        "Most AI trading demos are cherry-picked screenshots. Fake spreads. Zero overnight swaps. Zero margin calls. "
        "So we built Talyon TradeBench v1.0 — an open, peer-reviewed trading benchmark modeled on SWE-bench.",
        0.55,
    ),
    (
        "s2_benchmark_engine",
        "Every model faces 984 million real market ticks, live empirical broker spreads, next-bar open execution with real gap slippage, "
        "Wednesday triple overnight swaps, and permanent 50 percent stop-outs. Zero look-ahead leakage — audited across three independent review rounds.",
        0.55,
    ),
    (
        "s3_talyon_ai",
        "Inside Talyon, a 22-kilobyte pure-Rust neural network reads live price structure, spread friction, and tick orderflow "
        "in twelve microseconds on a single CPU core — zero GPU, zero cloud API fees — guarded by a hard pre-trade Margin Shield.",
        0.55,
    ),
    (
        "s4_head_to_head",
        "On 120 anonymized blind entries, Talyon leads post-spread quant alpha at plus 14.62 R, while frontier Google Gemini models sweep English reasoning traps 100 to 70. "
        "On 110 million synchronized November 2026 ticks, our standalone edge model is the only positive strategy on Core 8 at plus 23.15 R.",
        0.55,
    ),
    (
        "s5_margin_and_honesty",
        "Without pre-trade margin protection, six of seven AI models blow through retail margin. With symmetric Margin Guard enabled, all seven pass with zero margin calls. "
        "And we publish every track where our own model still loses — like daily macro against HistGBDT — completely openly.",
        0.55,
    ),
    (
        "s6_finale",
        "Every weight file, benchmark script, peer review, and model submission is open source today on GitHub and Hugging Face. "
        "Verify everything yourself — and submit your own model to Talyon TradeBench v1.0.",
        1.8,
    ),
]


async def synth_clips() -> list[dict]:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    clips = []
    for sid, text, pad_after in SCENES:
        mp3_p = OUT_DIR / f"{sid}.mp3"
        wav_p = OUT_DIR / f"{sid}.wav"
        comm = edge_tts.Communicate(text, VOICE, rate=RATE)
        await comm.save(str(mp3_p))
        subprocess.run(
            [FFMPEG, "-y", "-loglevel", "error", "-i", str(mp3_p), "-ar", "48000", "-ac", "1", "-c:a", "pcm_s16le", str(wav_p)],
            check=True,
        )
        with wave.open(str(wav_p), "rb") as wf:
            n_frames = wf.getnframes()
            sr = wf.getframerate()
            pcm = np.frombuffer(wf.readframes(n_frames), dtype=np.int16).astype(np.float32) / 32768.0
        # Trim trailing silence gently (> -45 dB)
        nz = np.where(np.abs(pcm) > 0.004)[0]
        if len(nz):
            pcm = pcm[max(0, nz[0] - 2400) : min(len(pcm), nz[-1] + 4800)]
        dur = len(pcm) / sr
        clips.append({"id": sid, "text": text, "pcm": pcm, "speech_dur": dur, "pad_after": pad_after})
    return clips


def synth_ambient_bed(total_samples: int, sr: int = 48000) -> np.ndarray:
    """Warm, restrained, low-pass filtered OpenAI/Anthropic keynote ambient synth pad + subtle heartbeat sub-pulse."""
    t = np.arange(total_samples, dtype=np.float64) / sr
    # Warm 4-chord progression (8 seconds per chord): Dm9 -> Bbmaj7 -> Fmaj9 -> Csus4
    chords = [
        [73.42, 146.83, 174.61, 220.00, 261.63, 329.63],   # Dm9
        [58.27, 116.54, 174.61, 220.00, 293.66, 349.23],   # Bbmaj7
        [87.31, 174.61, 220.00, 261.63, 329.63, 392.00],   # Fmaj9
        [65.41, 130.81, 174.61, 196.00, 261.63, 293.66],   # Csus4
    ]
    left = np.zeros(total_samples, dtype=np.float64)
    right = np.zeros(total_samples, dtype=np.float64)
    chord_sec = 8.0
    n_chords = int(math.ceil(t[-1] / chord_sec)) + 1
    for ci in range(n_chords):
        c_start = ci * chord_sec
        c_end = (ci + 1) * chord_sec
        i0 = max(0, int((c_start - 0.8) * sr))
        i1 = min(total_samples, int((c_end + 0.8) * sr))
        if i0 >= i1:
            continue
        tc = t[i0:i1] - c_start
        env = np.clip((tc + 0.8) / 1.6, 0.0, 1.0) * np.clip((chord_sec + 0.8 - tc) / 1.6, 0.0, 1.0)
        env = 0.5 - 0.5 * np.cos(math.pi * env)
        freqs = chords[ci % len(chords)]
        seg_l = np.zeros(i1 - i0, dtype=np.float64)
        seg_r = np.zeros(i1 - i0, dtype=np.float64)
        for fi, f in enumerate(freqs):
            gain = 0.28 if fi == 0 else (0.16 if fi == 1 else 0.085)
            det = 0.0018 * (fi - 2.5)
            seg_l += gain * np.sin(2.0 * math.pi * f * (1.0 - det) * tc + 0.3 * fi)
            seg_r += gain * np.sin(2.0 * math.pi * f * (1.0 + det) * tc + 0.7 * fi)
        left[i0:i1] += seg_l * env
        right[i0:i1] += seg_r * env

    # Subtle modern keynote pulse (soft muted 96 BPM thump + crystalline shimmer)
    beat_period = 60.0 / 96.0
    phase = (t % beat_period) / beat_period
    pulse = np.exp(-phase * 14.0) * np.sin(2.0 * math.pi * 62.0 * t) * 0.10
    left += pulse
    right += pulse

    # Gentle warm low-pass filter (cutoff 1100 Hz) so voiceover sits crystal-clear on top
    b, a = butter(3, 1100.0 / (0.5 * sr), btype="low")
    left = filtfilt(b, a, left)
    right = filtfilt(b, a, right)

    # Smooth fade in (1.2s) and fade out (2.2s)
    fi_n = min(int(1.2 * sr), total_samples // 4)
    fo_n = min(int(2.2 * sr), total_samples // 4)
    fade = np.ones(total_samples, dtype=np.float64)
    fade[:fi_n] = np.linspace(0.0, 1.0, fi_n)
    fade[-fo_n:] = np.linspace(1.0, 0.0, fo_n)
    left *= fade
    right *= fade

    stereo = np.stack([left, right], axis=1)
    peak = float(np.max(np.abs(stereo))) + 1e-9
    return (stereo / peak * 0.14).astype(np.float32)  # Restrained -17 dB ambient bed


def main() -> None:
    clips = asyncio.run(synth_clips())
    sr = 48000
    lead_in = 0.60
    cursor = lead_in
    timeline = []
    for c in clips:
        start = cursor
        end = start + c["speech_dur"] + c["pad_after"]
        timeline.append({
            "id": c["id"],
            "start": round(start, 3),
            "speech_end": round(start + c["speech_dur"], 3),
            "end": round(end, 3),
            "text": c["text"],
        })
        cursor = end

    total_dur = round(cursor + 0.4, 3)
    total_samples = int(math.ceil(total_dur * sr))
    bed = synth_ambient_bed(total_samples, sr)
    voice = np.zeros(total_samples, dtype=np.float32)

    for c, tl in zip(clips, timeline):
        i0 = int(round(tl["start"] * sr))
        pcm = c["pcm"]
        # Normalize voice clip cleanly
        rms = float(np.sqrt(np.mean(pcm * pcm))) + 1e-9
        pcm = np.clip(pcm * (0.16 / rms), -0.92, 0.92)
        i1 = min(total_samples, i0 + len(pcm))
        voice[i0:i1] = pcm[: i1 - i0]

    # Subtle sidechain ducking of ambient bed during active speech
    env_v = np.abs(voice)
    win = int(0.18 * sr)
    smooth_env = np.convolve(env_v, np.ones(win, dtype=np.float32) / win, mode="same")
    duck = 1.0 - 0.42 * np.clip(smooth_env / 0.06, 0.0, 1.0)
    master = np.zeros((total_samples, 2), dtype=np.float32)
    master[:, 0] = voice + bed[:, 0] * duck
    master[:, 1] = voice + bed[:, 1] * duck
    master = np.clip(master, -0.96, 0.96)

    wav_out = OUT_DIR / "master_audio.wav"
    with wave.open(str(wav_out), "wb") as wf:
        wf.setnchannels(2)
        wf.setsampwidth(2)
        wf.setframerate(sr)
        wf.writeframes((master * 32767.0).astype(np.int16).tobytes())

    manifest = {
        "voice": VOICE,
        "sample_rate": sr,
        "total_duration_s": total_dur,
        "scenes": timeline,
        "master_audio_wav": str(wav_out),
    }
    (OUT_DIR / "audio_manifest.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    print(f"AUDIO_OK total_dur={total_dur:.2f}s scenes={len(timeline)} -> {wav_out}")
    for tl in timeline:
        print(f"  {tl['id']:22s} | {tl['start']:5.2f}s -> {tl['end']:5.2f}s")


if __name__ == "__main__":
    main()
