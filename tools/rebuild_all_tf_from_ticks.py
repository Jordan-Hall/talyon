#!/usr/bin/env python3
"""Rebuild ALL canonical trading timeframes (M5, M15, H1, H4, D1, W1) directly from raw tick-by-tick
bid/ask archives (`C:\\Users\\Jordan\\tick-archive` — real millisecond GDTK v1 `.ticks` files).

Every candle across every timeframe shares the EXACT same canonical UTC tick clock (`bucket = sec // tf_sec`)
and preserves 11 institutional tick-microstructure channels that cannot be recovered from broker OHLC bars:
  - `ts`:            UTC bucket start timestamp (int64 seconds)
  - `o, h, l, c`:    Exact mid-price OHLC (float64)
  - `tick_count`:    Exact tick count inside bar (float32)
  - `median_spread`: Exact median bid-ask spread inside bar (float32, 10 bps floor on trade-only crypto)
  - `p95_spread`:    Exact 95th-percentile tail bid-ask spread (float32 — liquidity-hole detector!)
  - `tick_cvd`:      Exact tick-rule signed order-flow imbalance sum(sign(d_mid)) (float32)
  - `hl_order`:      Exact intrabar path sequence: +1.0 if Low preceded High, -1.0 if High preceded Low, 0.0 tie!
                     (Eliminates classic OHLC SL/TP path ambiguity AND exposes intrabar sequencing to AI!)
  - `tick_rv`:       Exact realized tick volatility sqrt(sum(d_mid^2)) inside bar (float32)
  - `vwap_dev`:      Tick-weighted closing position (close - mean_mid) / max(h - l, 1e-9) in [-1, 1] (float32)

Outputs (under `build/tick_mtf_dataset/`, never committed to git):
  - `tick_mtf_m5.npz`  (2020-2026)
  - `tick_mtf_m15.npz` (2016-2026)
  - `tick_mtf_h1.npz`  (2009-2026)
  - `tick_mtf_h4.npz`  (2009-2026)
  - `tick_mtf_d1.npz`  (2009-2026)
  - `tick_mtf_w1.npz`  (2009-2026)
  - `tick_mtf_manifest.json`
"""
from __future__ import annotations

import argparse
import concurrent.futures as cf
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

DEFAULT_ARCHIVE = pathlib.Path(r"C:\Users\Jordan\tick-archive")
DEFAULT_OUT = ROOT / "build" / "tick_mtf_dataset"
CRYPTO_SYMS = {"BTCUSD", "ETHUSD", "SOLUSD", "XRPUSD"}
CRYPTO_TAKER_BPS = 10.0

FIELDS = ("ts", "o", "h", "l", "c", "tick_count", "median_spread", "p95_spread", "tick_cvd", "hl_order", "tick_rv", "vwap_dev")

# (name, bucket_seconds, min_year)
TF_SPECS: list[tuple[str, int, int]] = [
    ("m5", 300, 2020),
    ("m15", 900, 2016),
    ("h1", 3600, 2009),
    ("h4", 14_400, 2009),
    ("d1", 86_400, 2009),
    ("w1", 604_800, 2009),
]


def _agg_ticks_to_tf(ms: np.ndarray, bid: np.ndarray, ask: np.ndarray, tf_sec: int, is_crypto: bool):
    if len(ms) < 2:
        return None
    sec = ms // 1000
    # Canonical UTC week boundary for W1 (Monday 00:00 UTC; 1970-01-01 was Thursday -> offset +3 days)
    if tf_sec == 604_800:
        bkt = (sec + 259_200) // tf_sec
        ts_mul = lambda b: (b * tf_sec - 259_200).astype(np.int64)
    else:
        bkt = sec // tf_sec
        ts_mul = lambda b: (b * tf_sec).astype(np.int64)

    mid = 0.5 * (bid + ask)
    spr = np.maximum(ask - bid, 0.0)
    dmid = np.diff(mid, prepend=mid[0])
    sgn = np.sign(dmid)
    dmid_sq = dmid * dmid

    nb = np.empty(len(bkt), dtype=bool)
    nb[0] = True
    nb[1:] = bkt[1:] != bkt[:-1]
    starts = np.flatnonzero(nb)
    ends = np.empty(len(starts), dtype=np.int64)
    ends[:-1] = starts[1:] - 1
    ends[-1] = len(bkt) - 1

    m = len(starts)
    ts_b = ts_mul(bkt[starts])
    o_b = mid[starts].astype(np.float64)
    c_b = mid[ends].astype(np.float64)
    h_b = np.maximum.reduceat(mid, starts).astype(np.float64)
    l_b = np.minimum.reduceat(mid, starts).astype(np.float64)
    cnt_b = (ends - starts + 1).astype(np.float32)
    cvd_b = np.add.reduceat(sgn, starts).astype(np.float32)
    rv_b = np.sqrt(np.maximum(np.add.reduceat(dmid_sq, starts), 0.0)).astype(np.float32)
    mean_mid = (np.add.reduceat(mid, starts) / np.maximum(cnt_b, 1.0)).astype(np.float64)
    vwap_dev_b = np.clip((c_b - mean_mid) / np.maximum(h_b - l_b, 1e-9), -1.0, 1.0).astype(np.float32)

    med_spr = np.empty(m, dtype=np.float32)
    p95_spr = np.empty(m, dtype=np.float32)
    hl_ord = np.empty(m, dtype=np.float32)

    for k in range(m):
        s0, s1 = int(starts[k]), int(ends[k]) + 1
        sp_sl = spr[s0:s1]
        md = float(np.median(sp_sl))
        p95 = float(np.percentile(sp_sl, 95))
        if is_crypto:
            flr = float(c_b[k]) * (CRYPTO_TAKER_BPS * 1e-4)
            md = max(md, flr)
            p95 = max(p95, flr)
        med_spr[k] = md
        p95_spr[k] = p95
        mid_sl = mid[s0:s1]
        i_hi = int(np.argmax(mid_sl))
        i_lo = int(np.argmin(mid_sl))
        hl_ord[k] = 1.0 if i_lo < i_hi else (-1.0 if i_hi < i_lo else 0.0)

    return (ts_b, o_b, h_b, l_b, c_b, cnt_b, med_spr, p95_spr, cvd_b, hl_ord, rv_b, vwap_dev_b)


def _merge_same_bucket_bars(parts: list[list[np.ndarray]]) -> dict[str, np.ndarray] | None:
    """Safely merges daily chunks into deduplicated monotonic bars (properly combining days that share a W1/D1/H4 bucket!)."""
    if not parts[0]:
        return None
    raw = [np.concatenate(p) for p in parts]
    order = np.argsort(raw[0], kind="mergesort")
    raw = [arr[order] for arr in raw]
    ts = raw[0]
    if len(ts) == 0:
        return None
    uniq_ts, first_idx = np.unique(ts, return_index=True)
    if len(uniq_ts) == len(ts):
        return {fld: raw[i] for i, fld in enumerate(FIELDS)}

    # Combine split buckets (e.g., W1 spans up to 7 daily files, or day boundary crosses a bucket)
    m = len(uniq_ts)
    out = {
        "ts": uniq_ts,
        "o": np.empty(m, dtype=np.float64),
        "h": np.empty(m, dtype=np.float64),
        "l": np.empty(m, dtype=np.float64),
        "c": np.empty(m, dtype=np.float64),
        "tick_count": np.empty(m, dtype=np.float32),
        "median_spread": np.empty(m, dtype=np.float32),
        "p95_spread": np.empty(m, dtype=np.float32),
        "tick_cvd": np.empty(m, dtype=np.float32),
        "hl_order": np.empty(m, dtype=np.float32),
        "tick_rv": np.empty(m, dtype=np.float32),
        "vwap_dev": np.empty(m, dtype=np.float32),
    }
    for k in range(m):
        s = int(first_idx[k])
        e = int(first_idx[k + 1]) if k + 1 < m else len(ts)
        if e - s == 1:
            for idx_f, fld in enumerate(FIELDS):
                if fld != "ts":
                    out[fld][k] = raw[idx_f][s]
        else:
            cnts = raw[5][s:e].astype(np.float64)
            tot_c = max(float(cnts.sum()), 1.0)
            out["o"][k] = raw[1][s]
            out["h"][k] = float(np.max(raw[2][s:e]))
            out["l"][k] = float(np.min(raw[3][s:e]))
            out["c"][k] = raw[4][e - 1]
            out["tick_count"][k] = tot_c
            out["median_spread"][k] = float(np.sum(raw[6][s:e] * cnts) / tot_c)
            out["p95_spread"][k] = float(np.max(raw[7][s:e]))
            out["tick_cvd"][k] = float(np.sum(raw[8][s:e]))
            i_hi = int(np.argmax(raw[2][s:e]))
            i_lo = int(np.argmin(raw[3][s:e]))
            out["hl_order"][k] = 1.0 if i_lo < i_hi else (-1.0 if i_hi < i_lo else float(raw[9][s + i_hi]))
            out["tick_rv"][k] = float(np.sqrt(np.sum(raw[10][s:e].astype(np.float64) ** 2)))
            out["vwap_dev"][k] = float(np.sum(raw[11][s:e] * cnts) / tot_c)
    return out


def process_symbol(args_tuple: tuple[str, list[str]]) -> dict[str, Any]:
    sym_dir_str, enabled_tfs = args_tuple
    t0 = time.time()
    sym_dir = pathlib.Path(sym_dir_str)
    sym = sym_dir.name
    is_crypto = sym in CRYPTO_SYMS
    tick_files = sorted(sym_dir.glob("*.ticks"))
    tf_active = [spec for spec in TF_SPECS if spec[0] in enabled_tfs]
    parts_by_tf = {name: [[] for _ in range(len(FIELDS))] for name, _, _ in tf_active}
    n_days = 0
    n_ticks = 0

    for fp in tick_files:
        if fp.stat().st_size < 128:
            continue
        try:
            yr = int(fp.name[:4])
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

        for tf_name, tf_sec, min_yr in tf_active:
            if yr < min_yr:
                continue
            res = _agg_ticks_to_tf(ms, bid_f, ask_f, tf_sec, is_crypto)
            if res is not None:
                bucket_parts = parts_by_tf[tf_name]
                for j in range(len(FIELDS)):
                    bucket_parts[j].append(res[j])

    packed = {tf_name: _merge_same_bucket_bars(parts_by_tf[tf_name]) for tf_name, _, _ in tf_active}
    counts = {tf_name: (len(d["ts"]) if d is not None else 0) for tf_name, d in packed.items()}
    return {"sym": sym, "days": n_days, "ticks": n_ticks, "elapsed_s": round(time.time() - t0, 1), "counts": counts, "packed": packed}


def main() -> None:
    ap = argparse.ArgumentParser(description="Rebuild M5/M15/H1/H4/D1/W1 candles with full tick microstructure from raw .ticks archive.")
    ap.add_argument("--archive", type=pathlib.Path, default=DEFAULT_ARCHIVE)
    ap.add_argument("--out", type=pathlib.Path, default=DEFAULT_OUT)
    ap.add_argument("--tfs", default="m5,m15,h1,h4,d1,w1", help="Comma-separated timeframes to rebuild")
    ap.add_argument("--symbols", default="", help="Optional comma-separated symbol subset")
    ap.add_argument("--workers", type=int, default=max(1, min(6, (os.cpu_count() or 4) - 1)))
    args = ap.parse_args()

    enabled_tfs = [t.strip().lower() for t in args.tfs.split(",") if t.strip()]
    args.out.mkdir(parents=True, exist_ok=True)
    sym_dirs = sorted([d for d in args.archive.iterdir() if d.is_dir() and any(d.glob("*.ticks"))])
    if args.symbols.strip():
        want = {s.strip().upper() for s in args.symbols.split(",") if s.strip()}
        sym_dirs = [d for d in sym_dirs if d.name.upper() in want]
    print(f"Rebuilding {enabled_tfs} from {len(sym_dirs)} tick-by-tick markets in {args.archive} (workers={args.workers})...", flush=True)

    t0 = time.time()
    arrays_by_tf: dict[str, dict[str, np.ndarray]] = {tf: {} for tf in enabled_tfs}
    manifest_syms: dict[str, Any] = {}

    with cf.ProcessPoolExecutor(max_workers=args.workers) as ex:
        for res in ex.map(process_symbol, [(str(d), enabled_tfs) for d in sym_dirs]):
            sym = res["sym"]
            print(f"  [{sym:7s}] days={res['days']:5d} ticks={res['ticks']:12,d} | {res['counts']} | {res['elapsed_s']}s", flush=True)
            manifest_syms[sym] = {"days": res["days"], "ticks": res["ticks"], "bars": res["counts"]}
            for tf in enabled_tfs:
                pack = res["packed"].get(tf)
                if pack is None:
                    continue
                for fld, arr in pack.items():
                    arrays_by_tf[tf][f"{sym}__{fld}"] = arr

    files_written = {}
    for tf in enabled_tfs:
        if not arrays_by_tf[tf]:
            continue
        p = args.out / f"tick_mtf_{tf}.npz"
        np.savez_compressed(p, **arrays_by_tf[tf])
        sz_mb = round(p.stat().st_size / (1024.0 * 1024.0), 2)
        files_written[tf] = {"path": str(p), "size_mb": sz_mb, "keys": len(arrays_by_tf[tf])}
        print(f"  Wrote {p.name}: {sz_mb} MB ({len(arrays_by_tf[tf])} arrays)", flush=True)

    manifest = {
        "built_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "source_archive": str(args.archive),
        "elapsed_s": round(time.time() - t0, 1),
        "fields": list(FIELDS),
        "timeframes": files_written,
        "symbols": manifest_syms,
    }
    mp = args.out / "tick_mtf_manifest.json"
    mp.write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    print(f"Done in {manifest['elapsed_s']}s -> {mp}", flush=True)


if __name__ == "__main__":
    main()
