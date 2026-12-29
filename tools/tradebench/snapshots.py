"""Blind snapshots shown to every model on TradeBench Tracks 3A, 3B, 3D and 4.

One builder for the chart (`tape6`) and the named numbers (`z`), the same one Track 2 uses, so a label
cannot drift from the value behind it.
"""
from __future__ import annotations

import pathlib
import sys
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import live_recent_ticks_v1 as lrt  # noqa: E402
import train_nexus_v5 as nv5  # noqa: E402
import train_nexus_v6 as nv6  # noqa: E402
import train_nexus_v92_30yr_gpu as seq_eng  # noqa: E402

LEGEND = {
    "tape6": "last 6 bars as an index from 100.00 (date and ticker hidden); the final value is the latest closed bar",
    "z": (
        "all from closed bars. r1/r3/r6/r12 = 1/3/6/12-bar return in ATR units (divided by sqrt of bars); "
        "ema = distance from EMA-20 in units of 2 ATR; teff = 10-bar net move / path length [-1,1]; "
        "rsi = RSI-14 rescaled to [-1,1] (0 = RSI 50); clv = close position in the bar [-1 low, 1 high]; "
        "wick = lower minus upper wick, 4-bar mean, ATR units; ofi = up minus down ticks, scaled [-3,3]; "
        "vol_z = log volume against its 20-bar mean; atr_sqz = log(ATR6/ATR48); hurst = trend persistence "
        "(above 0 trends, below 0 mean-reverts); rng_atr = bar range / ATR - 1; spr = spread / ATR; "
        "vol_acc = 3-bar change in vol_z"
    ),
}


def load_bars(sym: str, tf_min: int) -> dict[str, np.ndarray]:
    """Resample the 1-minute archive exactly as the outcome builder (`build_nexus_v5_dataset`) does."""
    path = nv5.find_f64_path(sym, nv6.SEARCH_DIRS)
    if path is None:
        raise FileNotFoundError(f"no price archive for {sym}")
    m1 = np.fromfile(path, dtype=np.float64).reshape(-1, 11)
    ts1 = m1[:, 0].astype(np.int64)
    b = ts1 // (tf_min * 60)
    starts = np.flatnonzero(np.r_[True, b[1:] != b[:-1]])
    ends = np.r_[starts[1:] - 1, len(ts1) - 1]
    ticks = np.add.reduceat(m1[:, 5], starts)
    up = np.add.reduceat(m1[:, 6], starts)
    dn = np.add.reduceat(m1[:, 7], starts)
    return {
        "ts": ts1[ends], "o": m1[starts, 1], "h": np.maximum.reduceat(m1[:, 2], starts),
        "l": np.minimum.reduceat(m1[:, 3], starts), "c": m1[ends, 4], "v": ticks,
        "spr": np.add.reduceat(m1[:, 9] * m1[:, 5], starts) / np.maximum(ticks, 1.0),
        "ofi": np.clip((up - dn) / np.maximum(up + dn, 1.0) * 3.0, -3.0, 3.0),
    }


class Snapshots:
    """Correct snapshots by (market, timeframe, bar close time)."""

    def __init__(self) -> None:
        self.cache: dict[tuple[str, str], tuple[dict[str, Any], dict[int, int]]] = {}

    def get(self, sym: str, hkey: str) -> tuple[dict[str, Any], dict[int, int]]:
        if (sym, hkey) not in self.cache:
            q = load_bars(sym, int(nv5.HORIZON_SPECS[hkey]["tf"]))
            d = seq_eng.build_universal_16f(q["ts"], q["o"], q["h"], q["l"], q["c"], q["v"], horizon=5,
                                            real_spread=q["spr"], real_tick_cvd=q["ofi"])
            full = {"X": d["X"], "seq": d["seq"]}
            # The builder returns only rows with a valid outcome; index by the timestamps it returns.
            self.cache[(sym, hkey)] = (full, {int(t): i for i, t in enumerate(d["ts"])})
        return self.cache[(sym, hkey)]

    def snap(self, sym: str, hkey: str, ts: int) -> dict[str, Any]:
        full, pos = self.get(sym, hkey)
        return lrt._build_blind_snap_16f(full, pos[int(ts)])


def check(name: str, snaps: list[dict[str, Any]]) -> None:
    """The chart and the numbers must describe the same bars."""
    tape = np.array([s["tape6"] for s in snaps])
    prev = np.c_[np.full(len(tape), 100.0), tape[:, :-1]]
    r1 = np.array([s["z"]["r1"] for s in snaps])
    c1 = float(np.corrcoef(((tape / prev) - 1.0)[:, -1], r1)[0, 1])
    print(f"  {name}: {len(snaps)} snapshots, last tape move vs r1 correlation = {c1:.3f}")
    if c1 < 0.98:
        raise SystemExit(f"{name}: snapshot numbers do not match the chart")
