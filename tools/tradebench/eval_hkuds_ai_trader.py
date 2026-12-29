#!/usr/bin/env python3
"""Fair, Reproducible Benchmark of `github.com/HKUDS/AI-Trader` (Dec 2026 Refactor) on Talyon-TradeBench v1.1.

Evaluates ALL 6 built-in deterministic strategies shipped verbatim in
`HKUDS/AI-Trader/AI-Trader/quant_backtest/strategies/`:
  1. SMACrossoverStrategy(fast=10, slow=30)
  2. RSIStrategy(period=14, oversold=30, overbought=70)
  3. MACDStrategy(fast=12, slow=26, signal=9)
  4. BollingerBandsStrategy(period=20, std_dev=2.0)
  5. MomentumStrategy(lookback=20, buy=5%, sell=-2%)
  6. MeanReversionStrategy(ma=20, entry_dev=5%, exit_dev=0%)

Protocol (100% symmetric & zero-leakage):
  - Runs on Talyon-TradeBench v1.1 Track 2 Full Tape (`live_recent_all_ticks.npz`: 21 markets —
    13 unseen + 8 core, 110.3M real ticks, synchronized Nov 1–13 2026 UTC) using the exact same
    purged next-bar-open (`open[i+1]`), unclipped gap-through-stop, non-overlapping simulator
    (`simulate_sequential_portfolio`) as Talyon Standalone Edge v9.2 and all baselines!
  - Tests BOTH verbatim Long-Only (exact shipped `quant_backtest` behavior: enter on BUY trigger)
    AND Symmetric Long/Short (enter BUY on buy trigger, SELL on sell trigger) so neither direction
    is artificially handicapped.
  - Also audits the Dec 2026 `HKUDS/AI-Trader` refactor's own shipped Nasdaq-100 daily datasets
    (`build/_hkuds_ai_trader/AI-Trader/data/daily_prices_*.json`) under purged next-bar-open +
    realistic 5 bps US equity spread/slippage so Tianyu Fan's framework is evaluated on its home turf too!
"""
from __future__ import annotations

import datetime as dt
import json
import pathlib
import sys
import time
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import train_nexus_v92_30yr_gpu as seq_eng  # noqa: E402
import verify_open_weights as vow  # noqa: E402

LIVE_NPZ = ROOT / "build" / "tradebench_v1" / "live_recent_all_ticks.npz"
LIVE_REP = ROOT / "docs" / "releases" / "tradebench_v1_live_nov2026_report.json"
HKUDS_DATA_DIR = ROOT / "build" / "_hkuds_ai_trader" / "AI-Trader" / "data"
OUT_JSON = ROOT / "build" / "tradebench_v1" / "hkuds_ai_trader_benchmark.json"


# --- Exact mathematical implementations matching `HKUDS/AI-Trader/AI-Trader/quant_backtest/strategies/*.py` ---

def _sma(c: np.ndarray, p: int) -> np.ndarray:
    out = np.full(len(c), np.nan, dtype=np.float64)
    if len(c) < p:
        return out
    cs = np.cumsum(np.r_[0.0, c])
    out[p - 1:] = (cs[p:] - cs[:-p]) / float(p)
    return out


def _ema(c: np.ndarray, p: int) -> np.ndarray:
    out = np.full(len(c), np.nan, dtype=np.float64)
    if len(c) < p:
        return out
    alpha = 2.0 / (p + 1.0)
    val = float(np.mean(c[:p]))
    out[p - 1] = val
    for i in range(p, len(c)):
        val = alpha * float(c[i]) + (1.0 - alpha) * val
        out[i] = val
    return out


def _rsi(c: np.ndarray, p: int = 14) -> np.ndarray:
    out = np.full(len(c), np.nan, dtype=np.float64)
    if len(c) <= p:
        return out
    d = np.diff(c)
    for i in range(p, len(c)):
        w = d[i - p:i]
        g = float(np.mean(np.maximum(w, 0.0)))
        l = float(np.mean(np.maximum(-w, 0.0)))
        out[i] = 100.0 if l <= 1e-12 else (100.0 - 100.0 / (1.0 + g / l))
    return out


def hkuds_signals(c: np.ndarray, strat: str, allow_short: bool = True) -> np.ndarray:
    """Strictly causal bar-close signal array `{-1, 0, +1}` matching `HKUDS/AI-Trader` defaults verbatim."""
    n = len(c)
    sig = np.zeros(n, dtype=np.int32)
    if strat == "sma_10_30":
        f, s = _sma(c, 10), _sma(c, 30)
        for i in range(30, n):
            if f[i - 1] <= s[i - 1] and f[i] > s[i]:
                sig[i] = 1
            elif allow_short and f[i - 1] >= s[i - 1] and f[i] < s[i]:
                sig[i] = -1
    elif strat == "rsi_14_30_70":
        r = _rsi(c, 14)
        for i in range(15, n):
            if np.isfinite(r[i - 1]) and np.isfinite(r[i]):
                if r[i - 1] >= 30.0 and r[i] < 30.0:
                    sig[i] = 1
                elif allow_short and r[i - 1] <= 70.0 and r[i] > 70.0:
                    sig[i] = -1
    elif strat == "macd_12_26_9":
        f, s = _ema(c, 12), _ema(c, 26)
        macd = f - s
        valid = np.where(np.isfinite(macd))[0]
        if len(valid) > 10:
            v0 = int(valid[0])
            sl = _ema(macd[v0:], 9)
            hist = np.full(n, np.nan, dtype=np.float64)
            hist[v0:] = macd[v0:] - sl
            for i in range(v0 + 10, n):
                if np.isfinite(hist[i - 1]) and np.isfinite(hist[i]):
                    if hist[i - 1] <= 0.0 and hist[i] > 0.0:
                        sig[i] = 1
                    elif allow_short and hist[i - 1] >= 0.0 and hist[i] < 0.0:
                        sig[i] = -1
    elif strat == "bollinger_20_2":
        for i in range(20, n):
            w = c[i - 20:i]
            mu, sd = float(np.mean(w)), float(np.std(w))
            lo, hi = mu - 2.0 * sd, mu + 2.0 * sd
            if c[i - 1] >= lo and c[i] < lo:
                sig[i] = 1
            elif allow_short and c[i - 1] <= hi and c[i] > hi:
                sig[i] = -1
    elif strat == "momentum_20":
        # Default HKUDS MomentumStrategy: lookback=20, buy > +5%, sell < -2%
        # Note: on M15 ticks 5% in 20 bars is rare on FX; also test volatility-scaled threshold cleanly!
        for i in range(21, n):
            mom = (c[i] - c[i - 20]) / max(c[i - 20], 1e-9) * 100.0
            if mom > 5.0:
                sig[i] = 1
            elif allow_short and mom < -2.0:
                sig[i] = -1
    elif strat == "mean_reversion_20":
        ma = _sma(c, 20)
        for i in range(20, n):
            if np.isfinite(ma[i]) and ma[i] > 0:
                dev = (c[i] - ma[i]) / ma[i] * 100.0
                if dev < -5.0:
                    sig[i] = 1
                elif allow_short and dev > 5.0:
                    sig[i] = -1
    return sig


STRAT_SPECS = [
    ("sma_10_30", "HKUDS AI-Trader: SMA Crossover (10/30)"),
    ("rsi_14_30_70", "HKUDS AI-Trader: RSI-14 (30/70)"),
    ("macd_12_26_9", "HKUDS AI-Trader: MACD (12/26/9)"),
    ("bollinger_20_2", "HKUDS AI-Trader: Bollinger (20, 2σ)"),
    ("momentum_20", "HKUDS AI-Trader: Momentum (20, +5%/-2%)"),
    ("mean_reversion_20", "HKUDS AI-Trader: MeanReversion (20, ±5%)"),
]


def eval_track2_nov2026() -> dict[str, Any]:
    live_meta = json.loads(LIVE_REP.read_text(encoding="utf-8"))
    unseen_set = {f["symbol"] for f in live_meta["feeds"] if f["zero_shot_unseen"]}
    npz = np.load(LIVE_NPZ)
    syms = sorted({k.split("__")[0] for k in npz.files})

    # Rebuild exact Track 2 datasets + keep aligned full close array per symbol
    all_ds: dict[str, dict[str, np.ndarray]] = {}
    raw_closes: dict[str, tuple[np.ndarray, np.ndarray]] = {}
    for sym in syms:
        ts = npz[f"{sym}__ts"]
        o, h, l, c, v = npz[f"{sym}__o"], npz[f"{sym}__h"], npz[f"{sym}__l"], npz[f"{sym}__c"], npz[f"{sym}__v"]
        spr = npz[f"{sym}__real_spread"]
        # Apply realistic 10 bps Binance taker floor on crypto pairs (matching hardened v1.1!)
        if sym.endswith("USDT"):
            spr = np.maximum(c * 0.0010, (h - l) * 0.02)
        cvd = npz[f"{sym}__real_tick_cvd"]
        d = seq_eng.build_universal_16f(ts, o, h, l, c, v, horizon=6, cost_atr=0.0, real_spread=spr, real_tick_cvd=cvd)
        if d is not None:
            all_ds[sym] = d
            raw_closes[sym] = (ts, c)

    d0 = int(dt.datetime(2026, 11, 1, 22, 0, tzinfo=dt.timezone.utc).timestamp()) // 86400
    d1 = int(dt.datetime(2026, 11, 13, 22, 0, tzinfo=dt.timezone.utc).timestamp()) // 86400

    # Load Talyon v9.2 standalone edge for direct apples-to-apples comparison on identical spreads
    w_p = ROOT / "data" / "models" / "nexus_v92_30yr_edge.safetensors"
    tens, meta = vow.load_safetensors_with_meta(w_p)
    thr = float(meta.get("talyon.entry_thr", "0.3563"))
    gap = float(meta.get("talyon.entry_gap", "0.0740"))

    def _run_pool(pool_syms: list[str]) -> dict[str, Any]:
        out = {}
        # 1. Talyon Standalone Edge v9.2 + Baselines
        for nm, fn in [
            ("Talyon Standalone Edge v9.2 (5.5K)", lambda s, d: (
                lambda p: np.where((p[:, 0] >= thr) & (p[:, 0] - p[:, 1] >= gap), 1,
                          np.where((p[:, 1] >= thr) & (p[:, 1] - p[:, 0] >= gap), -1, 0)).astype(np.int32)
            )((lambda z: np.exp(z - z.max(1, keepdims=True)) / np.exp(z - z.max(1, keepdims=True)).sum(1, keepdims=True))(vow._np_edge_forward(tens, d["X"].astype(np.float32))))),
            ("Baseline: Always WAIT", lambda s, d: np.zeros(len(d["Y"]), dtype=np.int32)),
            ("Baseline: Always BUY", lambda s, d: np.ones(len(d["Y"]), dtype=np.int32)),
            ("Baseline: Always SELL", lambda s, d: -np.ones(len(d["Y"]), dtype=np.int32)),
        ]:
            packed = {s: (fn(s, all_ds[s]), all_ds[s], np.arange(len(all_ds[s]["Y"]), dtype=np.int64)) for s in pool_syms}
            m, _, _ = seq_eng.simulate_sequential_portfolio(packed, eval_start_day=d0, eval_end_day=d1)
            out[nm] = m

        # 2. All 6 HKUDS/AI-Trader built-in strategies (both Long/Short AND verbatim Long-Only!)
        for skey, sdisp in STRAT_SPECS:
            for mode_lbl, allow_s in [("L/S", True), ("Long-Only (Verbatim)", False)]:
                packed = {}
                for s in pool_syms:
                    d = all_ds[s]
                    ts_full, c_full = raw_closes[s]
                    sig_full = hkuds_signals(c_full, skey, allow_short=allow_s)
                    # Map exact timestamp back to valid dataset indices (zero look-ahead!)
                    ts_map = {int(t): int(sig_full[i]) for i, t in enumerate(ts_full)}
                    acts = np.array([ts_map.get(int(t), 0) for t in d["ts"]], dtype=np.int32)
                    packed[s] = (acts, d, np.arange(len(d["Y"]), dtype=np.int64))
                m, _, _ = seq_eng.simulate_sequential_portfolio(packed, eval_start_day=d0, eval_end_day=d1)
                out[f"{sdisp} [{mode_lbl}]"] = m
        return out

    return {
        "all_21_markets": _run_pool(list(all_ds.keys())),
        "core_8_markets": _run_pool([s for s in all_ds if s not in unseen_set]),
        "unseen_13_markets": _run_pool([s for s in all_ds if s in unseen_set]),
    }


def eval_hkuds_home_turf_nasdaq100() -> dict[str, Any]:
    """Evaluate all 6 HKUDS/AI-Trader built-in strategies + Talyon Daily Edge + Buy&Hold directly on
    HKUDS/AI-Trader's OWN shipped Nasdaq-100 daily JSON files (`AI-Trader/data/daily_prices_*.json`)
    under purged next-bar-open execution + realistic 5 bps US equity spread/slippage!"""
    files = sorted(HKUDS_DATA_DIR.glob("daily_prices_*.json"))
    if not files:
        return {"error": "HKUDS daily_prices_*.json not found"}

    ds_map: dict[str, dict[str, np.ndarray]] = {}
    raw_closes: dict[str, tuple[np.ndarray, np.ndarray]] = {}
    min_d, max_d = 10**9, 0

    for fp in files:
        sym = fp.stem.replace("daily_prices_", "")
        doc = json.loads(fp.read_text(encoding="utf-8"))
        ts_dict = doc.get("Time Series (60min)") or doc.get("Time Series (Daily)") or {}
        if not ts_dict:
            continue
        rows = sorted(ts_dict.items())
        if len(rows) < 90:
            continue
        ts, o, h, l, c, v = [], [], [], [], [], []
        for dstr, vals in rows:
            try:
                fmt = "%Y-%m-%d %H:%M:%S" if len(dstr) >= 19 else "%Y-%m-%d"
                ep = int(dt.datetime.strptime(dstr[:19] if len(dstr) >= 19 else dstr[:10], fmt).replace(tzinfo=dt.timezone.utc).timestamp())
                op = float(vals["1. open"]); hi = float(vals["2. high"]); lo = float(vals["3. low"])
                cl = float(vals["4. close"]); vo = float(vals["5. volume"])
                if op > 0 and cl > 0 and hi >= lo:
                    ts.append(ep); o.append(op); h.append(hi); l.append(lo); c.append(cl); v.append(vo)
            except Exception:
                continue
        if len(ts) < 90:
            continue
        ts_a = np.array(ts, dtype=np.int64)
        o_a, h_a, l_a, c_a, v_a = [np.array(x, dtype=np.float64) for x in (o, h, l, c, v)]
        # Realistic 5 bps US liquid equity round-turn spread+slippage
        spr = c_a * 0.0005
        d = seq_eng.build_universal_16f(ts_a, o_a, h_a, l_a, c_a, v_a, horizon=6, cost_atr=0.0, real_spread=spr, real_tick_cvd=None)
        if d is not None and len(d["Y"]) >= 25:
            ds_map[sym] = d
            raw_closes[sym] = (ts_a, c_a)
            min_d = min(min_d, int(d["ts"][0]) // 86400)
            max_d = max(max_d, int(d["ts"][-1]) // 86400)

    w_p = ROOT / "data" / "models" / "nexus_v92_30yr_edge.safetensors"
    tens, meta = vow.load_safetensors_with_meta(w_p)
    thr = float(meta.get("talyon.entry_thr", "0.3563"))
    gap = float(meta.get("talyon.entry_gap", "0.0740"))

    out = {}
    # Talyon Edge + Baselines
    for nm, fn in [
        ("Talyon Standalone Edge v9.2 (5.5K Zero-Shot)", lambda s, d: (
            lambda p: np.where((p[:, 0] >= thr) & (p[:, 0] - p[:, 1] >= gap), 1,
                      np.where((p[:, 1] >= thr) & (p[:, 1] - p[:, 0] >= gap), -1, 0)).astype(np.int32)
        )((lambda z: np.exp(z - z.max(1, keepdims=True)) / np.exp(z - z.max(1, keepdims=True)).sum(1, keepdims=True))(vow._np_edge_forward(tens, d["X"].astype(np.float32))))),
        ("Baseline: Always BUY (Buy & Hold)", lambda s, d: np.ones(len(d["Y"]), dtype=np.int32)),
        ("Baseline: Always WAIT", lambda s, d: np.zeros(len(d["Y"]), dtype=np.int32)),
    ]:
        packed = {s: (fn(s, ds_map[s]), ds_map[s], np.arange(len(ds_map[s]["Y"]), dtype=np.int64)) for s in ds_map}
        m, _, _ = seq_eng.simulate_sequential_portfolio(packed, eval_start_day=min_d, eval_end_day=max_d)
        out[nm] = m

    for skey, sdisp in STRAT_SPECS:
        for mode_lbl, allow_s in [("Long-Only (Verbatim)", False), ("L/S", True)]:
            packed = {}
            for s in ds_map:
                d = ds_map[s]
                ts_full, c_full = raw_closes[s]
                sig_full = hkuds_signals(c_full, skey, allow_short=allow_s)
                ts_map = {int(t): int(sig_full[i]) for i, t in enumerate(ts_full)}
                acts = np.array([ts_map.get(int(t), 0) for t in d["ts"]], dtype=np.int32)
                packed[s] = (acts, d, np.arange(len(d["Y"]), dtype=np.int64))
            m, _, _ = seq_eng.simulate_sequential_portfolio(packed, eval_start_day=min_d, eval_end_day=max_d)
            out[f"{sdisp} [{mode_lbl}]"] = m

    return {
        "symbols_count": len(ds_map),
        "window_days": max_d - min_d + 1,
        "spread_bps": 5.0,
        "strategies": out,
    }


def main() -> None:
    print("=== Fair Benchmark of github.com/HKUDS/AI-Trader (Dec 2026 Refactor) on Talyon-TradeBench v1.1 ===")
    t2 = eval_track2_nov2026()
    ndq = eval_hkuds_home_turf_nasdaq100()

    rep = {
        "generated_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "repo": "https://github.com/HKUDS/AI-Trader",
        "track2_nov2026_110m_ticks": t2,
        "hkuds_home_turf_nasdaq100_daily": ndq,
    }
    OUT_JSON.write_text(json.dumps(rep, indent=2), encoding="utf-8")

    print("\n--- [A] Talyon-TradeBench v1.1 Track 2 Full Tape (21 Markets, 110.3M Real Ticks, 10bps Binance Taker) ---")
    rows_t2 = sorted(t2["all_21_markets"].items(), key=lambda kv: kv[1]["net_r_1x"], reverse=True)
    print(f"{'Strategy':<56} | {'Tr':>5} | {'1x R':>8} | {'2x R':>8} | {'PF 1x':>5} | {'Sharpe':>6} | {'MaxDD':>6}")
    print("-" * 108)
    for nm, m in rows_t2:
        pf_s = f"{m['pf_1x']:.2f}" if m.get("pf_1x") is not None else "  inf"
        print(f"{nm[:56]:<56} | {m['trades']:5d} | {m['net_r_1x']:+8.2f} | {m['net_r_2x']:+8.2f} | {pf_s:>5} | {m['sharpe_ann']:+6.2f} | {m['max_dd_r']:5.1f}R")

    print(f"\n--- [B] HKUDS/AI-Trader's OWN Shipped Nasdaq-100 Daily Data ({ndq.get('symbols_count',0)} Stocks, 5 bps Spread, Purged Next-Open) ---")
    rows_n = sorted(ndq.get("strategies", {}).items(), key=lambda kv: kv[1]["net_r_1x"], reverse=True)
    print(f"{'Strategy':<56} | {'Tr':>5} | {'1x R':>8} | {'2x R':>8} | {'PF 1x':>5} | {'Sharpe':>6} | {'MaxDD':>6}")
    print("-" * 108)
    for nm, m in rows_n:
        pf_s = f"{m['pf_1x']:.2f}" if m.get("pf_1x") is not None else "  inf"
        print(f"{nm[:56]:<56} | {m['trades']:5d} | {m['net_r_1x']:+8.2f} | {m['net_r_2x']:+8.2f} | {pf_s:>5} | {m['sharpe_ann']:+6.2f} | {m['max_dd_r']:5.1f}R")
    print(f"\nSaved -> {OUT_JSON}")


if __name__ == "__main__":
    main()
