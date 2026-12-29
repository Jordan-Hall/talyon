#!/usr/bin/env python3
"""Compile the 32.8 GB `C:\\Users\\Jordan\\tick-archive` (24 multi-asset real bid/ask tick markets, 2009-2026)
into compact, strictly causal Multi-Timeframe Mega-Datasets (`H1` + `M15`) for Paid Kaggle GPU XL training!

Preserves:
  - Exact mid-price OHLC (`o, h, l, c`) strictly aggregated inside each `[b*tf, (b+1)*tf)` bucket (ts = bucket start UTC)
  - Real tick count (`tick_count`)
  - Real median bid-ask spread (`median_spread`) with audited 10 bps Binance taker floor on trade-only crypto markets
  - Real tick-rule orderflow imbalance (`tick_cvd = sum(sign(d_mid))`)

Outputs (strictly under `build/mega_dataset/`, never committed to git):
  - `build/mega_dataset/mega_24markets_h1.npz`  (all years 2009-2026)
  - `build/mega_dataset/mega_24markets_m15.npz` (2016-2026 for blazing-fast high-volume intraday diversity)
  - `build/mega_dataset/mega_dataset_manifest.json`
"""
from __future__ import annotations

import concurrent.futures as cf
import datetime as dt
import json
import os
import pathlib
import sys
import time
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
from import_historical_ticks import decode_day  # noqa: E402

ARCHIVE_ROOT = pathlib.Path(r"C:\Users\Jordan\tick-archive")
OUT_DIR = ROOT / "build" / "mega_dataset"
CRYPTO_SYMS = {"BTCUSD", "ETHUSD", "SOLUSD", "XRPUSD"}
CRYPTO_TAKER_BPS = 10.0  # Audited TradeBench v1.1 round-turn taker cost floor


def _agg_day_tf(ms: np.ndarray, bid: np.ndarray, ask: np.ndarray, tf_sec: int, is_crypto: bool) -> tuple[np.ndarray, ...] | None:
    if len(ms) < 2:
        return None
    sec = ms // 1000
    bkt = sec // tf_sec
    mid = 0.5 * (bid + ask)
    spr = np.maximum(ask - bid, 0.0)
    dmid = np.diff(mid, prepend=mid[0])
    sgn = np.sign(dmid)

    nb = np.empty(len(bkt), dtype=bool)
    nb[0] = True
    nb[1:] = bkt[1:] != bkt[:-1]
    starts = np.flatnonzero(nb)
    ends = np.empty(len(starts), dtype=np.int64)
    ends[:-1] = starts[1:] - 1
    ends[-1] = len(bkt) - 1

    ts_b = (bkt[starts] * tf_sec).astype(np.int64)
    o_b = mid[starts].astype(np.float64)
    c_b = mid[ends].astype(np.float64)
    h_b = np.maximum.reduceat(mid, starts).astype(np.float64)
    l_b = np.minimum.reduceat(mid, starts).astype(np.float64)
    cnt_b = (ends - starts + 1).astype(np.float32)
    cvd_b = np.add.reduceat(sgn, starts).astype(np.float32)

    # Fast robust spread per bar: mean of clipped/median-like spread (exact median per bar loop is super fast for <= 96 bars/day!)
    spr_b = np.empty(len(starts), dtype=np.float32)
    for k in range(len(starts)):
        s0, s1 = int(starts[k]), int(ends[k]) + 1
        med = float(np.median(spr[s0:s1]))
        if is_crypto:
            med = max(med, float(c_b[k]) * (CRYPTO_TAKER_BPS * 1e-4))
        spr_b[k] = med
    return ts_b, o_b, h_b, l_b, c_b, cnt_b, spr_b, cvd_b


def process_symbol(sym_dir_str: str) -> dict[str, Any]:
    t0 = time.time()
    sym_dir = pathlib.Path(sym_dir_str)
    sym = sym_dir.name
    is_crypto = sym in CRYPTO_SYMS
    tick_files = sorted(sym_dir.glob("*.ticks"))
    h1_parts = [[] for _ in range(8)]
    m15_parts = [[] for _ in range(8)]
    n_days = 0
    n_ticks = 0

    for fp in tick_files:
        if fp.stat().st_size < 128:
            continue
        yr_str = fp.name[:4]
        try:
            yr = int(yr_str)
        except ValueError:
            yr = 2000
        try:
            (ms, bid, ask), digits = decode_day(fp.read_bytes())
        except Exception:
            continue
        if len(ms) < 10:
            continue
        scale = 10.0 ** (-int(digits))
        bid_f = bid.astype(np.float64) * scale
        ask_f = ask.astype(np.float64) * scale
        n_days += 1
        n_ticks += len(ms)

        r_h1 = _agg_day_tf(ms, bid_f, ask_f, 3600, is_crypto)
        if r_h1 is not None:
            for j in range(8):
                h1_parts[j].append(r_h1[j])
        if yr >= 2016:
            r_m15 = _agg_day_tf(ms, bid_f, ask_f, 900, is_crypto)
            if r_m15 is not None:
                for j in range(8):
                    m15_parts[j].append(r_m15[j])

    def _pack(parts: list[list[np.ndarray]]) -> dict[str, np.ndarray] | None:
        if not parts[0]:
            return None
        ts = np.concatenate(parts[0])
        # Deduplicate strictly monotonic timestamps if any day overlap exists
        order = np.argsort(ts, kind="mergesort")
        ts = ts[order]
        keep = np.r_[True, ts[1:] > ts[:-1]]
        idx = order[keep]
        names = ("ts", "o", "h", "l", "c", "tick_count", "median_spread", "tick_cvd")
        return {nm: np.concatenate(parts[j])[idx] for j, nm in enumerate(names)}

    h1_d = _pack(h1_parts)
    m15_d = _pack(m15_parts)

    # Save per-symbol temp files cleanly to keep parent RAM tiny!
    tmp_dir = OUT_DIR / "_per_sym"
    tmp_dir.mkdir(parents=True, exist_ok=True)
    h1_bars = len(h1_d["ts"]) if h1_d is not None else 0
    m15_bars = len(m15_d["ts"]) if m15_d is not None else 0
    if h1_d is not None:
        np.savez_compressed(tmp_dir / f"{sym}_h1.npz", **h1_d)
    if m15_d is not None:
        np.savez_compressed(tmp_dir / f"{sym}_m15.npz", **m15_d)

    yr0 = dt.datetime.fromtimestamp(int(h1_d["ts"][0]), tz=dt.timezone.utc).year if h1_bars else 0
    yr1 = dt.datetime.fromtimestamp(int(h1_d["ts"][-1]), tz=dt.timezone.utc).year if h1_bars else 0
    return {
        "symbol": sym, "days": n_days, "ticks": n_ticks,
        "h1_bars": h1_bars, "m15_bars": m15_bars,
        "years": f"{yr0}-{yr1}", "elapsed_s": round(time.time() - t0, 1),
    }


def main() -> None:
    t0 = time.time()
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    sym_dirs = sorted([str(p) for p in ARCHIVE_ROOT.iterdir() if p.is_dir()])
    workers = max(1, min(os.cpu_count() or 4, 8))
    print(f"=== Compiling 32.8 GB tick-archive ({len(sym_dirs)} markets) on {workers} workers ===", flush=True)

    summaries = []
    with cf.ProcessPoolExecutor(max_workers=workers) as ex:
        for res in ex.map(process_symbol, sym_dirs):
            summaries.append(res)
            print(
                f"  [{res['symbol']:7s}] {res['years']} | days={res['days']:4d} | ticks={res['ticks']:12,d} | "
                f"H1={res['h1_bars']:6,d} | M15={res['m15_bars']:7,d} | {res['elapsed_s']}s",
                flush=True,
            )

    # Merge into 2 clean compressed multi-asset .npz mega-datasets!
    tmp_dir = OUT_DIR / "_per_sym"
    h1_merged: dict[str, np.ndarray] = {}
    m15_merged: dict[str, np.ndarray] = {}
    for res in summaries:
        sym = res["symbol"]
        p1 = tmp_dir / f"{sym}_h1.npz"
        if p1.exists():
            z = np.load(p1, allow_pickle=False)
            for k in z.files:
                h1_merged[f"{sym}__{k}"] = z[k]
        p15 = tmp_dir / f"{sym}_m15.npz"
        if p15.exists():
            z = np.load(p15, allow_pickle=False)
            for k in z.files:
                m15_merged[f"{sym}__{k}"] = z[k]

    h1_out = OUT_DIR / "mega_24markets_h1.npz"
    m15_out = OUT_DIR / "mega_24markets_m15.npz"
    np.savez_compressed(h1_out, **h1_merged)
    np.savez_compressed(m15_out, **m15_merged)

    tot_ticks = sum(r["ticks"] for r in summaries)
    tot_h1 = sum(r["h1_bars"] for r in summaries)
    tot_m15 = sum(r["m15_bars"] for r in summaries)
    manifest = {
        "built_utc": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "elapsed_s": round(time.time() - t0, 1),
        "markets_count": len(summaries),
        "total_raw_ticks": tot_ticks,
        "total_h1_bars": tot_h1,
        "total_m15_bars": tot_m15,
        "h1_npz_mb": round(h1_out.stat().st_size / 1e6, 2),
        "m15_npz_mb": round(m15_out.stat().st_size / 1e6, 2),
        "markets": summaries,
    }
    (OUT_DIR / "mega_dataset_manifest.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    print(
        f"\n[MEGA DATASET DONE] {tot_ticks:,d} raw ticks -> H1={tot_h1:,d} bars ({manifest['h1_npz_mb']} MB), "
        f"M15={tot_m15:,d} bars ({manifest['m15_npz_mb']} MB) in {manifest['elapsed_s']}s!",
        flush=True,
    )


if __name__ == "__main__":
    main()
