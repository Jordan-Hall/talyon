"""Render the app's trade sounds: original, synthesised here, nothing sampled.

    python tools/trade_sounds.py        # writes android/shared/src/main/res/raw/trade_*.ogg

Needs numpy and soundfile (pip install soundfile). Each event has a default
and an alternative:

    trade_entry      quick upward swish          trade_entry_alt   two-note rising blip
    trade_tp         cash-register cha-ching     trade_tp_alt      bright rising arpeggio
    trade_sl         soft low thud               trade_sl_alt      soft falling two notes
    trade_update     light tick                  trade_update_alt  wood-block tock

The stop-loss sounds are kept quiet and low on purpose: a loss is news, not
an alarm. The random parts use fixed seeds, so a re-run gives the same files.
"""
from pathlib import Path

import numpy as np
import soundfile as sf

RATE = 44_100
OUT = Path(__file__).resolve().parents[1] / "android/shared/src/main/res/raw"


def t(seconds: float) -> np.ndarray:
    return np.arange(int(RATE * seconds)) / RATE


def env(n: int, attack: float, decay: float) -> np.ndarray:
    """Linear attack, exponential decay (decay = time constant in seconds)."""
    x = np.arange(n) / RATE
    a = np.clip(x / max(attack, 1e-4), 0, 1)
    return a * np.exp(-np.maximum(x - attack, 0) / decay)


def lowpass(x: np.ndarray, cutoff: np.ndarray | float) -> np.ndarray:
    """One-pole low-pass; cutoff may sweep (an array the length of x)."""
    cutoff = np.broadcast_to(np.asarray(cutoff, dtype=float), x.shape)
    alpha = 1 - np.exp(-2 * np.pi * cutoff / RATE)
    y = np.empty_like(x)
    acc = 0.0
    for i, (v, a) in enumerate(zip(x, alpha)):
        acc += a * (v - acc)
        y[i] = acc
    return y


def tone(freq: np.ndarray | float, seconds: float) -> np.ndarray:
    f = np.broadcast_to(np.asarray(freq, dtype=float), t(seconds).shape)
    return np.sin(2 * np.pi * np.cumsum(f) / RATE)


def bell(freq: float, seconds: float, decay: float) -> np.ndarray:
    """A small bell: a few inharmonic partials, the higher ones dying first."""
    out = np.zeros(int(RATE * seconds))
    for ratio, gain in ((1.0, 1.0), (2.76, 0.45), (5.4, 0.25), (8.93, 0.12)):
        out += gain * tone(freq * ratio, seconds) * env(len(out), 0.002, decay / ratio ** 0.5)
    return out


def place(total: float, *parts: tuple[float, np.ndarray]) -> np.ndarray:
    out = np.zeros(int(RATE * total))
    for start, sig in parts:
        i = int(RATE * start)
        n = min(len(sig), len(out) - i)
        out[i:i + n] += sig[:n]
    return out


def fade(x: np.ndarray, seconds: float = 0.02) -> np.ndarray:
    n = int(RATE * seconds)
    x = x.copy()
    x[-n:] *= np.linspace(1, 0, n)
    return x


def normalise(x: np.ndarray, peak_db: float) -> np.ndarray:
    return fade(x / np.max(np.abs(x)) * 10 ** (peak_db / 20))


def entry() -> np.ndarray:
    """An upward swish: noise through a rising filter, with a faint rising whistle."""
    d = 0.4
    n = int(RATE * d)
    noise = np.random.default_rng(7).standard_normal(n)
    sweep = np.geomspace(400, 7000, n)
    swish = lowpass(noise, sweep) - lowpass(noise, sweep * 0.35)
    shape = np.sin(np.pi * np.clip(t(d) / d, 0, 1)) ** 2
    whistle = tone(np.geomspace(500, 1800, n), d) * shape * 0.15
    return normalise(swish * shape + whistle, -4)


def entry_alt() -> np.ndarray:
    d = 0.35
    a = tone(659.3, 0.16) * env(int(RATE * 0.16), 0.004, 0.06)
    b = tone(987.8, 0.25) * env(int(RATE * 0.25), 0.004, 0.08)
    return normalise(place(d, (0, a), (0.09, b)), -5)


def take_profit() -> np.ndarray:
    """Cha-ching: a mechanical clack, then a bright bell with a coin shimmer."""
    d = 0.8
    rng = np.random.default_rng(11)
    clack_n = int(RATE * 0.05)
    clack = (lowpass(rng.standard_normal(clack_n), 3500) * env(clack_n, 0.001, 0.008)
             + 0.6 * tone(180, 0.05) * env(clack_n, 0.001, 0.012))
    cha = lowpass(rng.standard_normal(int(RATE * 0.07)), 6000) * env(int(RATE * 0.07), 0.003, 0.02)
    ching = bell(2093.0, 0.7, 0.32) + 0.7 * bell(2637.0, 0.7, 0.28)
    shimmer = np.zeros(int(RATE * 0.6))
    for _ in range(18):
        start = rng.uniform(0.0, 0.45)
        f = rng.uniform(4800, 8200)
        ping = tone(f, 0.08) * env(int(RATE * 0.08), 0.001, 0.02) * rng.uniform(0.08, 0.2)
        i = int(RATE * start)
        shimmer[i:i + len(ping)] += ping[:len(shimmer) - i]
    return normalise(place(d, (0, clack), (0.05, cha), (0.1, ching), (0.14, shimmer)), -3)


def take_profit_alt() -> np.ndarray:
    notes = (1046.5, 1318.5, 1568.0, 2093.0)
    parts = [(0.07 * i, bell(f, 0.45, 0.18) * (0.8 + 0.1 * i)) for i, f in enumerate(notes)]
    return normalise(place(0.7, *parts), -4)


def stop_loss() -> np.ndarray:
    """A soft low thud: a falling low sine with a muffled knock. Quiet on purpose."""
    d = 0.4
    n = int(RATE * d)
    body = tone(np.geomspace(110, 52, n), d) * env(n, 0.004, 0.09)
    knock = lowpass(np.random.default_rng(3).standard_normal(n), 400) * env(n, 0.001, 0.015) * 0.6
    return normalise(body + knock, -9)


def stop_loss_alt() -> np.ndarray:
    a = tone(440.0, 0.2) * env(int(RATE * 0.2), 0.006, 0.06)
    b = tone(329.6, 0.3) * env(int(RATE * 0.3), 0.006, 0.09)
    return normalise(place(0.45, (0, a), (0.13, b)), -10)


def update() -> np.ndarray:
    n = int(RATE * 0.09)
    click = tone(2200, 0.09) * env(n, 0.0005, 0.008)
    tick = lowpass(np.random.default_rng(5).standard_normal(n), 5000) * env(n, 0.0005, 0.003) * 0.4
    return normalise(click + tick, -8)


def update_alt() -> np.ndarray:
    n = int(RATE * 0.12)
    block = tone(880, 0.12) * env(n, 0.001, 0.025) + 0.4 * tone(1760 * 1.5, 0.12) * env(n, 0.001, 0.01)
    return normalise(block, -8)


SOUNDS = {
    "trade_entry": entry, "trade_entry_alt": entry_alt,
    "trade_tp": take_profit, "trade_tp_alt": take_profit_alt,
    "trade_sl": stop_loss, "trade_sl_alt": stop_loss_alt,
    "trade_update": update, "trade_update_alt": update_alt,
}


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    for name, render in SOUNDS.items():
        path = OUT / f"{name}.ogg"
        sf.write(path, render().astype(np.float32), RATE, format="OGG", subtype="VORBIS")
        print(f"{path.relative_to(OUT.parents[5])}  {path.stat().st_size} bytes")


if __name__ == "__main__":
    main()
