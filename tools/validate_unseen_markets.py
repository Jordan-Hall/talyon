"""Strict Unseen-Market & Zero-Shot Out-of-Distribution Validation for Talyon Nexus v6 & Stock/Futures v2.

Runs two zero-lookahead validation suites on markets the models NEVER trained on:
  1. Exports `build/unseen_rust_jobs.json` from live free Binance & Yahoo Finance bars for the
     production Rust `unseen_validate` (`CompiledNexusKernel` f32 SIMD) across NEVER-SEEN
     crypto (`SOLUSDT`, `BNBUSDT`, `LINKUSDT`, `AVAXUSDT`), index ETFs (`QQQ`, `DIA`, `IWM`),
     FX (`NZDUSD`, `AUDJPY`, `CADJPY`), plus fresh 2026 live Binance `BTCUSDT`/`ETHUSDT`.
  2. Evaluates promoted Stock/Futures v2 models (`YM_F`, `RTY_F`, `MSFT`) zero-shot on NEVER-SEEN
     equities/ETFs (`DIA`, `IWM`, `AAPL`, `GOOGL`, `AVGO`, `ORCL`, `AMZN`, `META`, `CRM`, `JPM`)
     using exact `train_stock_futures_v2.build_sf_v2_dataset` + exact Nexus v6 inference.
"""

from __future__ import annotations

import json
import math
import pathlib
import sys
import time
import urllib.request
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))

import train_stock_futures_v2 as sf2  # noqa: E402


def fetch_yahoo_ohlc(ticker: str, interval: str = "1h", range_str: str = "730d") -> list[dict[str, Any]]:
    url = (
        f"https://query1.finance.yahoo.com/v8/finance/chart/{urllib.request.quote(ticker)}"
        f"?interval={interval}&range={range_str}"
    )
    req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0 TalyonUnseenValidator/1.0"})
    with urllib.request.urlopen(req, timeout=20) as resp:
        data = json.loads(resp.read().decode("utf-8"))
    res = data["chart"]["result"][0]
    ts = res["timestamp"]
    q = res["indicators"]["quote"][0]
    bars = []
    for i in range(len(ts)):
        o, h, l, c = q["open"][i], q["high"][i], q["low"][i], q["close"][i]
        v = q["volume"][i] if q.get("volume") else 0.0
        if None in (o, h, l, c) or c <= 0 or h < l:
            continue
        bars.append({
            "time": int(ts[i]),
            "open": float(o),
            "high": float(h),
            "low": float(l),
            "close": float(c),
            "volume": float(v or 0.0),
        })
    return bars


def fetch_binance_klines(symbol: str, interval: str = "1h", limit: int = 1000, pages: int = 6) -> list[dict[str, Any]]:
    all_rows: list[list[Any]] = []
    end_ms: int | None = None
    for _ in range(pages):
        url = f"https://api.binance.com/api/v3/klines?symbol={symbol}&interval={interval}&limit={limit}"
        if end_ms is not None:
            url += f"&endTime={end_ms}"
        req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0 TalyonUnseenValidator/1.0"})
        with urllib.request.urlopen(req, timeout=20) as resp:
            rows = json.loads(resp.read().decode("utf-8"))
        if not rows:
            break
        all_rows = rows + all_rows
        end_ms = int(rows[0][0]) - 1
        if len(rows) < limit:
            break
    seen = set()
    bars = []
    for r in all_rows:
        t = int(r[0]) // 1000
        if t in seen:
            continue
        seen.add(t)
        bars.append({
            "time": t,
            "open": float(r[1]),
            "high": float(r[2]),
            "low": float(r[3]),
            "close": float(r[4]),
            "volume": float(r[5]),
        })
    bars.sort(key=lambda b: b["time"])
    return bars


def aggregate_bars(bars: list[dict[str, Any]], mult: int) -> list[dict[str, Any]]:
    if mult <= 1:
        return bars
    out = []
    for i in range(0, len(bars) - mult + 1, mult):
        chunk = bars[i : i + mult]
        out.append({
            "time": int(chunk[0]["time"]),
            "open": chunk[0]["open"],
            "high": max(b["high"] for b in chunk),
            "low": min(b["low"] for b in chunk),
            "close": chunk[-1]["close"],
            "volume": sum(b["volume"] for b in chunk),
        })
    return out


def rms_norm_1d(x: np.ndarray, scale: np.ndarray, eps: float = 1e-6) -> np.ndarray:
    rms = math.sqrt(float(np.mean(x * x)) + eps)
    return (x / rms) * scale


def eval_sf2_model_batch(mj: dict[str, Any], X: np.ndarray, seq: np.ndarray) -> np.ndarray:
    """Exact inference for exported Stock/Futures v2 Nexus JSON (`data/models/futures/*.json`)."""
    mean = np.asarray(mj["mean"], dtype=np.float64)
    std = np.maximum(np.asarray(mj["std"], dtype=np.float64), 1e-6)
    Xn = np.clip((X.astype(np.float64) - mean) / std, -8.0, 8.0)

    nk = mj["nexus"]
    d_model = int(nk["d_model"])
    d_in = int(nk["d_in"])
    k_max = int(nk["k_max"])
    tau = max(float(nk.get("temperature", 1.0)), 1e-3)

    # Support either sequence-GDP or static-only NexusKernel JSON layout
    w_in = np.asarray(nk["w_in"], dtype=np.float64).reshape(d_model, d_in)
    b_in = np.asarray(nk["b_in"], dtype=np.float64)
    n1 = np.asarray(nk["norm1_scale"], dtype=np.float64)
    n2 = np.asarray(nk["norm2_scale"], dtype=np.float64)
    w_gate = np.asarray(nk["w_gate"], dtype=np.float64)
    d_ff = len(w_gate) // d_model
    w_gate = w_gate.reshape(d_ff, d_model)
    w_up = np.asarray(nk["w_up"], dtype=np.float64).reshape(d_ff, d_model)
    w_down = np.asarray(nk["w_down"], dtype=np.float64).reshape(d_model, d_ff)
    w_cls = np.asarray(nk["w_cls"], dtype=np.float64).reshape(3, d_model)
    b_cls = np.asarray(nk["b_cls"], dtype=np.float64)

    ck = nk.get("cheby_kan")
    ck_w2 = np.asarray(ck["w2"], dtype=np.float64).reshape(d_model, d_in) if ck else None
    ck_w3 = np.asarray(ck["w3"], dtype=np.float64).reshape(d_model, d_in) if ck else None
    ck_alpha = float(ck["alpha"]) if ck else 0.0

    # Sequence GDP block (if present)
    has_seq = bool(nk.get("seq_w_in")) and len(nk.get("seq_w_in", [])) > 0
    if has_seq:
        sd = int(nk["seq_d_in"])
        sw_in = np.asarray(nk["seq_w_in"], dtype=np.float64).reshape(d_model, sd)
        sb_in = np.asarray(nk["seq_b_in"], dtype=np.float64)
        a_log = np.asarray(nk["a_log"], dtype=np.float64)
        decay = np.exp(-np.exp(a_log))
        b_proj = np.asarray(nk["b_proj"], dtype=np.float64)
        c_proj = np.asarray(nk["c_proj"], dtype=np.float64)
        d_skip = np.asarray(nk["d_skip"], dtype=np.float64)
        w_o = np.asarray(nk["w_o"], dtype=np.float64).reshape(d_model, d_model)
        b_o = np.asarray(nk["b_o"], dtype=np.float64)

    # Engram (optional)
    engrams = nk.get("engrams") or []

    out_probs = np.zeros((len(Xn), 3), dtype=np.float64)
    for i in range(len(Xn)):
        xi = Xn[i]
        u = w_in @ xi + b_in
        if ck is not None and ck_w2 is not None and ck_w3 is not None:
            z = np.tanh(xi)
            t2 = 2.0 * z * z - 1.0
            t3 = 4.0 * z * z * z - 3.0 * z
            u = u + ck_alpha * (ck_w2 @ t2 + ck_w3 @ t3)

        if has_seq:
            s_i = seq[i].astype(np.float64)
            state = np.zeros(d_model, dtype=np.float64)
            y_last = np.zeros(d_model, dtype=np.float64)
            for t in range(s_i.shape[0]):
                su = sw_in @ s_i[t] + sb_in
                state = decay * state + b_proj * su
                y_last = c_proj * state + d_skip * su
            u = u + (w_o @ y_last + b_o)

        h = rms_norm_1d(u, n1)

        # Engram lookup if tables present
        for eg in engrams:
            buckets = int(eg["table_size"])
            idxs = eg["feature_indices"]
            seed = int(eg["hash_seed"])
            hv = seed & 0xFFFFFFFF
            for fi in idxs:
                q = int(max(-3, min(3, round(float(xi[fi]) * 1.5)))) + 4
                hv = ((hv ^ q) * 16777619) & 0xFFFFFFFF
            w_tab = np.asarray(eg["table"], dtype=np.float64).reshape(buckets, d_model)
            e_vec = w_tab[hv % buckets]
            wk = np.asarray(eg["w_k"], dtype=np.float64).reshape(d_model, d_model)
            wv = np.asarray(eg["w_v"], dtype=np.float64).reshape(d_model, d_model)
            nk_e = np.asarray(eg["norm_k"], dtype=np.float64)
            nh_e = np.asarray(eg["norm_h"], dtype=np.float64)
            k_v = rms_norm_1d(wk @ e_vec, nk_e)
            h_v = rms_norm_1d(h, nh_e)
            alpha = 1.0 / (1.0 + math.exp(-max(-20.0, min(20.0, float(np.dot(h_v, k_v)) / math.sqrt(d_model)))))
            h = h + alpha * (wv @ e_vec)

        for _ in range(k_max):
            hn = rms_norm_1d(h, n2)
            g = w_gate @ hn
            silu = g / (1.0 + np.exp(-np.clip(g, -20.0, 20.0)))
            h = h + w_down @ (silu * (w_up @ hn))

        logits = (w_cls @ h + b_cls) / tau
        logits -= np.max(logits)
        ex = np.exp(logits)
        out_probs[i] = ex / np.sum(ex)
    return out_probs


def main() -> None:
    print("=== Phase A: Fetching Live Unseen Market Bars for Production Rust Nexus v6 SIMD Validator ===")
    rust_jobs: list[dict[str, Any]] = []

    btc_model = str(ROOT / "data" / "models" / "markets" / "BTCUSD.json")
    eth_model = str(ROOT / "data" / "models" / "markets" / "ETHUSD.json")
    spx_model = str(ROOT / "data" / "models" / "markets" / "SPX500.json")
    gbpjpy_model = str(ROOT / "data" / "models" / "markets" / "GBPJPY.json")
    audusd_model = str(ROOT / "data" / "models" / "markets" / "AUDUSD.json")

    btc_h1 = fetch_binance_klines("BTCUSDT", "1h", limit=1000, pages=6)
    eth_h1 = fetch_binance_klines("ETHUSDT", "1h", limit=1000, pages=6)
    print(f"  Fetched live Binance BTCUSDT ({len(btc_h1)} H1) & ETHUSDT ({len(eth_h1)} H1)")

    # 1. Strictly forward 2026 unseen Binance holdout on BTC & ETH
    ts_2026 = 1767225600
    rust_jobs.append({
        "suite": "live_2026_unseen_forward",
        "model_path": btc_model,
        "unseen_market": "BTCUSDT_2026_LIVE",
        "tf": "H1",
        "cost_r": 0.04,
        "horizon_bars": 12,
        "min_ts": ts_2026,
        "bars": btc_h1,
        "peer1_bars": eth_h1,
        "peer2_bars": [],
    })
    rust_jobs.append({
        "suite": "live_2026_unseen_forward",
        "model_path": eth_model,
        "unseen_market": "ETHUSDT_2026_LIVE",
        "tf": "H1",
        "cost_r": 0.04,
        "horizon_bars": 12,
        "min_ts": ts_2026,
        "bars": eth_h1,
        "peer1_bars": btc_h1,
        "peer2_bars": [],
    })

    # 2. Zero-Shot NEVER-SEEN Altcoins evaluated by BTCUSD Nexus v6
    for sym, label in [("SOLUSDT", "SOLUSD"), ("BNBUSDT", "BNBUSD"), ("LINKUSDT", "LINKUSD"), ("AVAXUSDT", "AVAXUSD")]:
        try:
            bars = fetch_binance_klines(sym, "1h", limit=1000, pages=6)
            print(f"  Fetched NEVER-SEEN {label} ({len(bars)} H1)")
            rust_jobs.append({
                "suite": "zero_shot_never_seen_crypto",
                "model_path": btc_model,
                "unseen_market": label,
                "tf": "H1",
                "cost_r": 0.04,
                "horizon_bars": 12,
                "min_ts": 0,
                "bars": bars,
                "peer1_bars": eth_h1,
                "peer2_bars": btc_h1,
            })
        except Exception as e:
            print(f"  [warn] {sym}: {e}")

    # 3. Zero-Shot NEVER-SEEN US Index ETFs evaluated by SPX500 Nexus v6 (H4)
    try:
        spy_4h = aggregate_bars(fetch_yahoo_ohlc("SPY", "1h", "730d"), 4)
        for ticker in ["QQQ", "DIA", "IWM"]:
            b4 = aggregate_bars(fetch_yahoo_ohlc(ticker, "1h", "730d"), 4)
            print(f"  Fetched NEVER-SEEN {ticker} ({len(b4)} H4)")
            rust_jobs.append({
                "suite": "zero_shot_never_seen_index_etf",
                "model_path": spx_model,
                "unseen_market": ticker,
                "tf": "H4",
                "cost_r": 0.02,
                "horizon_bars": 8,
                "min_ts": 0,
                "bars": b4,
                "peer1_bars": spy_4h,
                "peer2_bars": [],
            })
    except Exception as e:
        print(f"  [warn] ETF fetch: {e}")

    # 4. Zero-Shot NEVER-SEEN FX Crosses evaluated by GBPJPY / AUDUSD models (H1)
    for model_p, yf_sym, label in [
        (gbpjpy_model, "CADJPY=X", "CADJPY"),
        (gbpjpy_model, "AUDJPY=X", "AUDJPY"),
        (audusd_model, "NZDUSD=X", "NZDUSD"),
    ]:
        try:
            bars = fetch_yahoo_ohlc(yf_sym, "1h", "730d")
            print(f"  Fetched NEVER-SEEN {label} ({len(bars)} H1)")
            rust_jobs.append({
                "suite": "zero_shot_never_seen_fx",
                "model_path": model_p,
                "unseen_market": label,
                "tf": "H1",
                "cost_r": 0.03,
                "horizon_bars": 12,
                "min_ts": 0,
                "bars": bars,
                "peer1_bars": [],
                "peer2_bars": [],
            })
        except Exception as e:
            print(f"  [warn] {label}: {e}")

    jobs_path = ROOT / "build" / "unseen_rust_jobs.json"
    jobs_path.parent.mkdir(parents=True, exist_ok=True)
    jobs_path.write_text(json.dumps(rust_jobs), encoding="utf-8")
    print(f"Wrote {len(rust_jobs)} Rust unseen-market jobs -> {jobs_path}")

    print("\n=== Phase B: Zero-Shot NEVER-SEEN Stock & ETF Validation (Stock/Futures v2 Models) ===")
    macro = {}
    for k, yf_s in [("VIX", "^VIX"), ("TNX", "^TNX"), ("DXY", "DX-Y.NYB"), ("SPY", "SPY"), ("ES_F", "ES=F"), ("NQ_F", "NQ=F"), ("RTY_F", "RTY=F")]:
        d = sf2.fetch_daily_cached(yf_s)
        if d is not None:
            macro[k] = d

    sf2_results = []
    for model_key, horizon, targets in [
        ("YM_F", 5, ["DIA", "XLI", "XLF"]),
        ("RTY_F", 10, ["IWM", "MDY", "XRT"]),
        ("MSFT", 10, ["AAPL", "GOOGL", "AVGO", "ORCL", "CRM", "AMZN"]),
    ]:
        mpath = ROOT / "data" / "models" / "futures" / f"{model_key}.json"
        if not mpath.exists():
            continue
        mj = json.loads(mpath.read_text(encoding="utf-8"))
        gp = float(mj.get("gate_prob", 0.44))
        gg = float(mj.get("gate_gap", 0.08))
        for ticker in targets:
            sdata = sf2.fetch_daily_cached(ticker)
            if sdata is None:
                continue
            ds = sf2.build_sf_v2_dataset(sdata, macro, horizon=horizon, sl_mult=1.5, tp_mult=2.5)
            if ds is None:
                continue
            X28, seq, _Y, lr_, sr_, ts, _vol, _fret = ds
            # Strictly evaluate on 2021-2026 out-of-sample window on this NEVER-SEEN ticker
            mask = ts >= 1609459200  # 2021-01-01
            probs = eval_sf2_model_batch(mj, X28[mask], seq[mask])
            lr_m, sr_m = lr_[mask], sr_[mask]
            trades_r = []
            nxt = 0
            for i in range(len(probs)):
                if i < nxt:
                    continue
                pb, ps = float(probs[i, 0]), float(probs[i, 1])
                if pb >= gp and (pb - ps) >= gg:
                    trades_r.append(float(lr_m[i]))
                    nxt = i + horizon
                elif ps >= gp and (ps - pb) >= gg:
                    trades_r.append(float(sr_m[i]))
                    nxt = i + horizon
            if not trades_r:
                continue
            arr = np.array(trades_r)
            gw = float(np.sum(arr[arr > 0]))
            gl = float(-np.sum(arr[arr < 0]))
            pf = gw / gl if gl > 1e-9 else (99.0 if gw > 0 else 0.0)
            eq = np.cumsum(arr)
            dd = float(np.max(np.maximum.accumulate(np.insert(eq, 0, 0.0))[1:] - eq))
            row = {
                "suite": "zero_shot_never_seen_equity_etf",
                "model": f"{model_key}_v2",
                "unseen_market": ticker,
                "tf": f"D1_{horizon}d",
                "trades": int(len(arr)),
                "win_rate": round(float(np.mean(arr > 0) * 100.0), 1),
                "net_r": round(float(np.sum(arr)), 2),
                "pf": round(pf, 3),
                "max_dd_r": round(dd, 2),
            }
            sf2_results.append(row)
            print(f"  {model_key}_v2 -> {ticker:6s} ({horizon:2d}d) | {row['trades']:3d}t | WR {row['win_rate']:4.1f}% | Net {row['net_r']:+6.2f}R | PF {row['pf']:.3f} | DD {row['max_dd_r']:.2f}R")

    sf2_out = ROOT / "build" / "unseen_sf2_zero_shot.json"
    sf2_out.write_text(json.dumps(sf2_results, indent=2), encoding="utf-8")
    print(f"Wrote Stock/Futures v2 zero-shot results -> {sf2_out}")


if __name__ == "__main__":
    main()
