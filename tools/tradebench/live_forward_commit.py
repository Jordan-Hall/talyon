#!/usr/bin/env python3
"""Talyon-TradeBench v1.0 — SHA-256 Hash-Chained Live Forward Audit Ledger.

PEER-REVIEW HARDENED:
  1. Uses exact Binance candle CLOSE timestamp `r[6]` (filters strictly `int(r[6]) < now_ms`).
  2. Uses exact 16 unique causal features matching training (`X[:, 15] = vol_accel`, zero duplicates!).
  3. Zero dependency on GPU training modules (`torch` not imported).
  4. Hash-chains `prev_commitment_sha256` across entries, so editing one entry breaks the later ones. The chain alone
     cannot show that a whole ledger was thrown away and restarted from GENESIS (this happened twice on 25 Dec 2026);
     `audit_integrity.py` therefore also checks that every committed version is a prefix of the current one.
  5. `--verify` verifies every hash chain link, verifies `weights_sha256`, fetches NOW-CLOSED future
     candles from Binance for resolved entries (`now_ms > bar_close_ts + horizon`), scores real
     next-bar-open live OOS R return, and exits NONZERO (`sys.exit(1)`) on any integrity failure!
"""
from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import pathlib
import sys
import time
import urllib.request
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import verify_open_weights as vow  # noqa: E402

LEDGER_PATH = ROOT / "docs" / "releases" / "live_forward_ledger.jsonl"
WEIGHTS_CANDIDATES = [
    ROOT / "data" / "models" / "nexus_v92_30yr_edge.safetensors",
    ROOT / "build" / "open_formats" / "nexus_v92_30yr_edge.safetensors",
    ROOT / "data" / "models" / "nexus_v92_standalone_edge.safetensors",
]
LIVE_PAIRS = ["BTCUSDT", "ETHUSDT", "SOLUSDT", "XRPUSDT", "LINKUSDT", "EURUSDT"]
UA = {"User-Agent": "Mozilla/5.0 (Talyon-TradeBench/1.0)"}


def _fetch_closed_m15(pair: str, limit: int = 120) -> dict[str, np.ndarray]:
    now_ms = int(time.time() * 1000)
    url = f"https://api.binance.com/api/v3/klines?symbol={pair}&interval=15m&limit={limit}"
    rows = json.loads(urllib.request.urlopen(urllib.request.Request(url, headers=UA), timeout=15).read().decode("utf-8"))
    # Strictly filter to ALREADY-CLOSED candles (`close_time_ms < now_ms`)
    rows = [r for r in rows if int(r[6]) < now_ms]
    ts_open = np.array([int(r[0]) // 1000 for r in rows], dtype=np.int64)
    ts_close = np.array([int(r[6]) // 1000 for r in rows], dtype=np.int64)
    o = np.array([float(r[1]) for r in rows], dtype=np.float64)
    h = np.array([float(r[2]) for r in rows], dtype=np.float64)
    l = np.array([float(r[3]) for r in rows], dtype=np.float64)
    c = np.array([float(r[4]) for r in rows], dtype=np.float64)
    v = np.array([float(r[5]) for r in rows], dtype=np.float64)
    nt = np.array([float(r[8]) for r in rows], dtype=np.float64)
    tb = np.array([float(r[9]) for r in rows], dtype=np.float64)
    cvd = np.clip(((tb - np.maximum(v - tb, 0.0)) / np.maximum(v, 1e-9)) * 2.5, -3.0, 3.0)
    # Causal per-bar spread + realistic 10 bps round-turn exchange taker fee floor (zero look-ahead!)
    spr = np.maximum(c * 0.0010, (h - l) * 0.02)
    return {"ts_open": ts_open, "ts_close": ts_close, "o": o, "h": h, "l": l, "c": c, "v": nt, "spr": spr, "cvd": cvd}


def _compute_latest_16f(raw: dict[str, np.ndarray]) -> tuple[np.ndarray, float]:
    """Exact 16 unique strictly causal features matching `train_nexus_v92_30yr_gpu.build_universal_16f`."""
    o, h, l, c, v, spr, cvd = raw["o"], raw["h"], raw["l"], raw["c"], raw["v"], raw["spr"], raw["cvd"]
    n = len(c)
    prev_c = np.r_[c[0], c[:-1]]
    tr = np.maximum(h - l, np.maximum(np.abs(h - prev_c), np.abs(l - prev_c)))
    atr14 = np.maximum(np.convolve(tr, np.ones(14) / 14.0, mode="full")[:n], 1e-9)
    atr6 = np.maximum(np.convolve(tr, np.ones(6) / 6.0, mode="full")[:n], 1e-9)
    atr48 = np.maximum(np.convolve(tr, np.ones(48) / 48.0, mode="full")[:n], 1e-9)

    def _r(k: int) -> float:
        return float(np.clip((c[-1] - c[-1 - k]) / (atr14[-1] * np.sqrt(k)), -5.0, 5.0))

    ema = c[0]
    for x in c[1:]:
        ema = (2.0 / 21.0) * x + (19.0 / 21.0) * ema
    ema_d = float(np.clip((c[-1] - ema) / (atr14[-1] * 2.0), -5.0, 5.0))
    dc = np.diff(c, prepend=c[0])
    teff = float(np.clip((c[-1] - c[-11]) / max(float(np.abs(dc[-10:]).sum()), 1e-9), -1.0, 1.0))
    up = float(np.maximum(dc[-14:], 0.0).mean())
    dn = float(np.maximum(-dc[-14:], 0.0).mean())
    rsi_c = float(np.clip(2.0 * (up / max(up + dn, 1e-9)) - 1.0, -1.0, 1.0))
    clv = float(np.clip((2.0 * c[-1] - h[-1] - l[-1]) / max(h[-1] - l[-1], 1e-9), -1.0, 1.0))
    lo_w = np.minimum(o, c) - l; hi_w = h - np.maximum(o, c)
    wick = float(np.clip(np.mean((lo_w[-4:] - hi_w[-4:]) / atr14[-4:]), -3.0, 3.0))
    v_ma = np.maximum(np.convolve(v, np.ones(20) / 20.0, mode="full")[:n], 1.0)
    vol_z_arr = np.clip(np.log((v + 1.0) / (v_ma + 1.0)), -3.0, 3.0)
    vol_z = float(vol_z_arr[-1])
    vol_accel = float(np.clip(vol_z_arr[-1] - vol_z_arr[-4], -3.0, 3.0))
    of = float(np.clip(cvd[-1], -3.0, 3.0))
    sqz = float(np.clip(np.log(atr6[-1] / atr48[-1]), -2.5, 2.5))
    lr1 = np.diff(np.log(np.maximum(c[-36:], 1e-9)))
    lr4 = np.log(np.maximum(c[-32:], 1e-9) / np.maximum(c[-36:-4], 1e-9))
    hurst = float(np.clip(np.log((float(np.mean(lr4 * lr4)) + 1e-12) / (4.0 * float(np.mean(lr1[-32:] * lr1[-32:])) + 1e-12)), -2.5, 2.5))
    rng_atr = float(np.clip((h[-1] - l[-1]) / atr14[-1] - 1.0, -2.0, 4.0))
    spr_atr = float(np.clip(spr[-1] / atr14[-1], 0.0, 0.5))
    x16 = np.array([[_r(1), _r(3), _r(6), _r(12), ema_d, teff, rsi_c, clv, wick, of, vol_z, sqz, hurst, rng_atr, spr_atr, vol_accel]], dtype=np.float32)
    return x16, float(atr14[-1])


def commit_live_predictions() -> None:
    w_path = next((p for p in WEIGHTS_CANDIDATES if p.exists()), None)
    if w_path is None:
        raise FileNotFoundError("Standalone edge weights not found.")
    tens, meta = vow.load_safetensors_with_meta(w_path)
    thr = float(meta.get("talyon.entry_thr", "0.36"))
    gap = float(meta.get("talyon.entry_gap", "0.06"))
    model_sha = hashlib.sha256(w_path.read_bytes()).hexdigest()

    prev_sha = "GENESIS"
    if LEDGER_PATH.exists():
        lines = [l.strip() for l in LEDGER_PATH.read_text(encoding="utf-8").splitlines() if l.strip()]
        if lines:
            prev_sha = json.loads(lines[-1]).get("commitment_sha256", "GENESIS")

    now_utc = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    preds = []
    for pair in LIVE_PAIRS:
        raw = _fetch_closed_m15(pair)
        x, atr = _compute_latest_16f(raw)
        z = vow._np_edge_forward(tens, x)[0]
        e = np.exp(z - z.max()); p = e / e.sum()
        act = "BUY" if (p[0] >= thr and p[0] - p[1] >= gap) else ("SELL" if (p[1] >= thr and p[1] - p[0] >= gap) else "WAIT")
        preds.append({
            "symbol": pair,
            "bar_open_ts": int(raw["ts_open"][-1]),
            "bar_close_ts": int(raw["ts_close"][-1]),
            "close_px": round(float(raw["c"][-1]), 6),
            "atr14": round(atr, 6),
            "spr_px": round(float(raw["spr"][-1]), 8),
            "spr_atr": round(float(x[0, 14]), 5),
            "action": act,
            "p_buy": round(float(p[0]), 4), "p_sell": round(float(p[1]), 4), "p_wait": round(float(p[2]), 4),
        })

    payload = {
        "protocol": "Talyon-TradeBench-v1.0-HashChained-Forward-Ledger",
        "prev_commitment_sha256": prev_sha,
        "committed_utc": now_utc,
        "timeframe": "M15",
        "horizon_bars": 6,
        "weights_file": w_path.name,
        "weights_sha256": model_sha,
        "thresholds": {"thr": thr, "gap": gap},
        "predictions": preds,
    }
    canonical = json.dumps(payload, sort_keys=True, separators=(",", ":")).encode("utf-8")
    payload["commitment_sha256"] = hashlib.sha256(canonical).hexdigest()

    LEDGER_PATH.parent.mkdir(parents=True, exist_ok=True)
    with LEDGER_PATH.open("a", encoding="utf-8") as fp:
        fp.write(json.dumps(payload) + "\n")
    print(f"Appended hash-chained live forward entry ({len(preds)} pairs, prev={prev_sha[:10]} -> sha256={payload['commitment_sha256'][:16]}...) -> {LEDGER_PATH}")


def _score_resolved_prediction(pr: dict[str, Any], horizon: int = 6) -> float | None:
    """Fetch NOW-CLOSED future Binance M15 bars strictly AFTER `bar_close_ts` and score next-bar-open R."""
    act = str(pr["action"]).upper()
    if act not in ("BUY", "SELL"):
        return 0.0
    start_ms = (int(pr["bar_close_ts"]) + 1) * 1000
    now_ms = int(time.time() * 1000)
    if now_ms < start_ms + horizon * 900_000:
        return None  # Horizon not yet closed
    url = f"https://api.binance.com/api/v3/klines?symbol={pr['symbol']}&interval=15m&startTime={start_ms}&limit={horizon + 2}"
    rows = json.loads(urllib.request.urlopen(urllib.request.Request(url, headers=UA), timeout=15).read().decode("utf-8"))
    rows = [r for r in rows if int(r[6]) < now_ms][:horizon]
    if len(rows) < horizon:
        return None
    fill_px = float(rows[0][1])
    risk = max(float(pr["atr14"]) * 1.25, 1e-9)
    # Deduct UNCLIPPED spr_px when present (never clip 10 bps fees at 0.5 * ATR!)
    c_r = (float(pr["spr_px"]) / risk) if "spr_px" in pr else (float(pr.get("spr_atr", 0.02)) * float(pr["atr14"]) / risk)
    gross = None
    for k_i, r in enumerate(rows):
        op, hi, lo, cl = float(r[1]), float(r[2]), float(r[3]), float(r[4])
        if act == "BUY":
            if k_i >= 1 and op <= fill_px - risk: gross = (op - fill_px) / risk; break
            if lo <= fill_px - risk: gross = -1.0; break
            if k_i >= 1 and op >= fill_px + 1.8 * risk: gross = (op - fill_px) / risk; break
            if hi >= fill_px + 1.8 * risk: gross = 1.8; break
        else:
            if k_i >= 1 and op >= fill_px + risk: gross = (fill_px - op) / risk; break
            if hi >= fill_px + risk: gross = -1.0; break
            if k_i >= 1 and op <= fill_px - 1.8 * risk: gross = (fill_px - op) / risk; break
            if lo <= fill_px - 1.8 * risk: gross = 1.8; break
    if gross is None:
        last_c = float(rows[-1][4])
        gross = ((last_c - fill_px) if act == "BUY" else (fill_px - last_c)) / risk
    return gross - c_r


def verify_ledger() -> None:
    if not LEDGER_PATH.exists():
        print("No live forward ledger yet; run --commit first.")
        return
    lines = [l.strip() for l in LEDGER_PATH.read_text(encoding="utf-8").splitlines() if l.strip()]
    expected_prev = "GENESIS"
    all_ok = True
    w_path = next((p for p in WEIGHTS_CANDIDATES if p.exists()), None)
    cur_w_sha = hashlib.sha256(w_path.read_bytes()).hexdigest() if w_path else None

    for idx, line in enumerate(lines, start=1):
        rec = json.loads(line)
        claimed = rec.pop("commitment_sha256", "")
        recomp = hashlib.sha256(json.dumps(rec, sort_keys=True, separators=(",", ":")).encode("utf-8")).hexdigest()
        hash_ok = (claimed == recomp)
        chain_ok = (rec.get("prev_commitment_sha256") == expected_prev)
        w_ok = (cur_w_sha is None or rec.get("weights_sha256") == cur_w_sha)
        expected_prev = claimed
        if not (hash_ok and chain_ok and w_ok):
            all_ok = False
        # Score any resolved live horizons against real closed Binance candles
        res_r, res_n = 0.0, 0
        for pr in rec.get("predictions", []):
            rv = _score_resolved_prediction(pr, int(rec.get("horizon_bars", 6)))
            if rv is not None and pr["action"] in ("BUY", "SELL"):
                res_r += rv; res_n += 1
        print(f"  Entry #{idx} ({rec.get('committed_utc')}): sha_ok={hash_ok} chain_ok={chain_ok} weights_match={w_ok} | resolved_active={res_n} ({res_r:+.2f}R)")

    if not all_ok:
        print("[FAIL] Live forward ledger hash-chain verification FAILED!")
        sys.exit(1)
    print(f"[OK] Verified {len(lines)}/{len(lines)} hash-chained live forward entries.")


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--commit", action="store_true")
    ap.add_argument("--verify", action="store_true")
    args = ap.parse_args()
    if args.commit:
        commit_live_predictions()
    if args.verify or not args.commit:
        verify_ledger()


if __name__ == "__main__":
    main()
