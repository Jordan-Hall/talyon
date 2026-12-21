#!/usr/bin/env python3
"""Train deep 2-hidden-layer Triple-Barrier trading decision networks (24 -> 128 -> 64 -> 3).

Upgrades over v1/v2:
  1. 24 strictly-causal features (exact parity with `crates/talyon-core/src/trade_model.rs`):
     - Original 8 candle/return/EMA21/RSI/hour/IBS features
     - Fast & structural trend slopes (EMA9/21, EMA21/50, EMA50/200, close vs EMA200)
     - Intraday UTC VWAP distance & with-VWAP momentum
     - 3-bar estimated order-flow delta
     - Volatility regime (ATR14 vs rolling 100-bar mean) & bar range expansion
     - Prior-day high/low position, Donchian-20 & Donchian-50 breakout positions
     - Unmitigated opposing-FVG bias (AwayFromOpposingFvg) & FullEngulfing/wick balance
     - Session regime (London/NY active vs Asia chop) & momentum acceleration
  2. Triple-Barrier Labeling (Lopez de Prado):
     - Buy  (0): Long hits +TP*ATR before -SL*ATR (conservative SL-first, after real spread)
     - Sell (1): Short hits -TP*ATR before +SL*ATR (conservative SL-first, after real spread)
     - Flat (2): Chop / neither hits TP cleanly / ambiguous whipsaw
  3. 2-hidden-layer ReLU MLP (24 -> 128 -> 64 -> 3 = 11,651 params) trained for 80 epochs
     with Dropout + AdamW + cosine LR schedule + early stopping on holdout log-loss.
  4. Full real-cost trade simulation on the chronological 30% holdout across confidence gates.

Outputs:
  - data/models/swing.json (22 H1/D1 series across FX, Gold, Indices, Crypto, Commodities)
  - data/models/scalp.json (Real-spread XAUUSD M5 + BTCUSD M5 quick-scalping model)
"""

from __future__ import annotations

import json
import math
import sys
import time
import urllib.request
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parent.parent
BARS = ROOT / "data" / "bars"
DATA = ROOT / "data"
OUT = ROOT / "data" / "models"

F = 24
H1 = 128
H2 = 64
C = 3

PROMOTED_H1 = [
    "xauusd", "audusd", "eurusd", "gbpusd", "usdjpy", "usdcad", "eurjpy", "gbpjpy",
    "ger40", "nas100", "sp500",
]
PROMOTED_D1 = ["btcusd", "xauusd", "nas100", "ger40", "sp500"]
YAHOO_FILL = {
    "XAGUSD": "SI=F",
    "US30": "^DJI",
    "USOIL": "CL=F",
    "USDCHF": "USDCHF=X",
    "NZDUSD": "NZDUSD=X",
    "ETHUSD": "ETH-USD",
}


def ema_series(values: np.ndarray, period: int) -> np.ndarray:
    n = len(values)
    out = np.full(n, np.nan, dtype=np.float64)
    if n < period or period <= 0:
        return out
    k = 2.0 / (period + 1.0)
    prev = float(values[:period].mean())
    out[period - 1] = prev
    for i in range(period, n):
        prev = values[i] * k + prev * (1.0 - k)
        out[i] = prev
    return out


def compute_features_and_triple_barrier(
    bars: list[tuple],
    horizon: int,
    sl_atr: float,
    tp_atr: float,
    extra_cost: float = 0.0,
):
    """Exact 24-feature extraction (matches Rust trade_model.rs) + Triple-Barrier labeling.
    Each bar tuple: (time, open, high, low, close, volume, spread).
    Returns: (X[N,24], Y[N], long_r[N], short_r[N], cost_r[N]).
    """
    n = len(bars)
    if n <= 21 + horizon:
        empty = np.empty(0, dtype=np.float64)
        return np.empty((0, F), np.float32), np.empty(0, np.int32), empty, empty, empty

    ts = np.array([b[0] for b in bars], dtype=np.int64)
    o = np.array([b[1] for b in bars], dtype=np.float64)
    h = np.array([b[2] for b in bars], dtype=np.float64)
    l = np.array([b[3] for b in bars], dtype=np.float64)
    c = np.array([b[4] for b in bars], dtype=np.float64)
    v = np.array([max(b[5], 1.0) for b in bars], dtype=np.float64)
    sp = np.array([b[6] + extra_cost for b in bars], dtype=np.float64)

    ema9 = ema_series(c, 9)
    ema21 = ema_series(c, 21)
    ema50 = ema_series(c, 50)
    ema200 = ema_series(c, 200)
    ema50_f = np.where(np.isfinite(ema50), ema50, ema21)
    ema200_f = np.where(np.isfinite(ema200), ema200, ema50_f)

    prev_c = np.empty_like(c)
    prev_c[0] = c[0]
    prev_c[1:] = c[:-1]
    tr = np.maximum(h - l, np.maximum(np.abs(h - prev_c), np.abs(l - prev_c)))
    atr = np.full(n, np.nan, dtype=np.float64)
    cs_tr = np.cumsum(tr)
    atr[13] = cs_tr[13] / 14.0
    atr[14:] = (cs_tr[14:] - cs_tr[:-14]) / 14.0

    # Rolling 100-bar ATR mean
    atr_mean = np.full(n, np.nan, dtype=np.float64)
    va = np.nan_to_num(atr, nan=0.0)
    cs_a = np.cumsum(va)
    for i in range(13, n):
        start = max(13, i - 99)
        cnt = i - start + 1
        s = cs_a[i] - (cs_a[start - 1] if start > 0 else 0.0)
        atr_mean[i] = s / cnt

    # RSI(14) matching Rust rsi_at
    dc = np.diff(c, prepend=c[0])
    cs_g = np.cumsum(np.where(dc >= 0.0, dc, 0.0))
    cs_l = np.cumsum(np.where(dc < 0.0, -dc, 0.0))
    rsi = np.full(n, np.nan, dtype=np.float64)
    for i in range(14, n):
        gs = cs_g[i] - cs_g[i - 14]
        ls = cs_l[i] - cs_l[i - 14]
        rsi[i] = 100.0 if ls == 0.0 else (100.0 - 100.0 / (1.0 + gs / ls))

    # Intraday UTC VWAP + Prior Day High/Low
    days = ts // 86400
    vwap = np.empty(n, dtype=np.float64)
    pdh = np.full(n, np.nan, dtype=np.float64)
    pdl = np.full(n, np.nan, dtype=np.float64)
    cur_day = -1
    day_hi, day_lo = -1e18, 1e18
    prev_hi, prev_lo = np.nan, np.nan
    cum_pv, cum_v = 0.0, 0.0
    for i in range(n):
        d = days[i]
        if d != cur_day:
            if cur_day != -1:
                prev_hi, prev_lo = day_hi, day_lo
            cur_day = d
            day_hi, day_lo = h[i], l[i]
            cum_pv, cum_v = 0.0, 0.0
        else:
            if h[i] > day_hi: day_hi = h[i]
            if l[i] < day_lo: day_lo = l[i]
        tp = (h[i] + l[i] + c[i]) / 3.0
        cum_pv += tp * v[i]
        cum_v += v[i]
        vwap[i] = cum_pv / cum_v
        pdh[i] = prev_hi
        pdl[i] = prev_lo

    # Opposing FVG bias (last 16 active FVGs)
    fvg_bias = np.zeros(n, dtype=np.float64)
    bull_fvgs: list[tuple[float, float]] = []
    bear_fvgs: list[tuple[float, float]] = []
    for i in range(2, n):
        if bull_fvgs:
            bull_fvgs = [(lo, hi) for (lo, hi) in bull_fvgs if l[i] > lo]
        if bear_fvgs:
            bear_fvgs = [(lo, hi) for (lo, hi) in bear_fvgs if h[i] < hi]
        if l[i] > h[i - 2]:
            bull_fvgs.append((h[i - 2], l[i]))
            if len(bull_fvgs) > 16: bull_fvgs.pop(0)
        if h[i] < l[i - 2]:
            bear_fvgs.append((h[i], l[i - 2]))
            if len(bear_fvgs) > 16: bear_fvgs.pop(0)
        ai = atr[i]
        if math.isfinite(ai) and ai > 0.0:
            ci = c[i]
            opp_bear = any((lo >= ci - 0.1 * ai and lo <= ci + 1.5 * ai) for (lo, _hi) in bear_fvgs)
            opp_bull = any((hi <= ci + 0.1 * ai and hi >= ci - 1.5 * ai) for (_lo, hi) in bull_fvgs)
            has_bull = len(bull_fvgs) > 0
            has_bear = len(bear_fvgs) > 0
            if not opp_bear and has_bull and not has_bear:
                fvg_bias[i] = 1.0
            elif not opp_bull and has_bear and not has_bull:
                fvg_bias[i] = -1.0
            elif opp_bear and not opp_bull:
                fvg_bias[i] = -0.5
            elif opp_bull and not opp_bear:
                fvg_bias[i] = 0.5

    # Donchian 20 & 50 positions
    don20 = np.zeros(n, dtype=np.float64)
    don50 = np.zeros(n, dtype=np.float64)
    for i in range(21, n):
        ai = atr[i]
        if not (math.isfinite(ai) and ai > 0.0): continue
        hh20 = h[i - 20:i + 1].max()
        ll20 = l[i - 20:i + 1].min()
        don20[i] = (c[i] - ll20) / max(hh20 - ll20, ai) - 0.5
        s50 = max(0, i - 49)
        hh50 = h[s50:i + 1].max()
        ll50 = l[s50:i + 1].min()
        don50[i] = (c[i] - ll50) / max(hh50 - ll50, ai) - 0.5

    rng = np.maximum(h - l, 1e-9)
    body_pol = (c - o) / rng
    flow3 = np.zeros(n, dtype=np.float64)
    flow3[2:] = (body_pol[2:] + body_pol[1:-1] + body_pol[:-2]) / 3.0

    upper_w = h - np.maximum(o, c)
    lower_w = np.minimum(o, c) - l
    eng_wick = (lower_w - upper_w) / rng
    bull_eng = np.zeros(n, dtype=bool)
    bear_eng = np.zeros(n, dtype=bool)
    bull_eng[1:] = (c[1:] > o[1:]) & (c[1:] > h[:-1]) & (l[1:] <= l[:-1])
    bear_eng[1:] = (c[1:] < o[1:]) & (c[1:] < l[:-1]) & (h[1:] >= h[:-1])
    eng_wick = np.where(bull_eng, 1.0, np.where(bear_eng, -1.0, eng_wick))

    idx = np.arange(21, n - horizon)
    a_i = atr[idx]
    ok = (
        np.isfinite(a_i) & (a_i > 0.0)
        & np.isfinite(ema21[idx]) & np.isfinite(rsi[idx])
        & np.isfinite(atr_mean[idx]) & (atr_mean[idx] > 0.0)
    )
    idx = idx[ok]
    # Bar index of each sample, for callers that need its time (walk-forward folds).
    compute_features_and_triple_barrier.last_idx = idx
    if len(idx) == 0:
        empty = np.empty(0, dtype=np.float64)
        return np.empty((0, F), np.float32), np.empty(0, np.int32), empty, empty, empty

    a_i = atr[idx]
    r1 = np.clip((c[idx] - c[idx - 1]) / a_i, -8.0, 8.0)
    r4 = np.clip((c[idx] - c[idx - 4]) / a_i, -8.0, 8.0)
    r16 = np.clip((c[idx] - c[idx - 16]) / a_i, -8.0, 8.0)
    d_ema21 = np.clip((c[idx] - ema21[idx]) / a_i, -8.0, 8.0)
    rsi_n = (rsi[idx] - 50.0) / 50.0
    body_n = body_pol[idx]
    hours = (ts[idx] % 86400) // 3600
    hour_n = (hours / 23.0) * 2.0 - 1.0
    ibs = (c[idx] - l[idx]) / rng[idx]
    e9_21 = np.clip((ema9[idx] - ema21[idx]) / a_i, -6.0, 6.0)
    e21_50 = np.clip((ema21[idx] - ema50_f[idx]) / a_i, -8.0, 8.0)
    d_vwap = np.clip((c[idx] - vwap[idx]) / a_i, -6.0, 6.0)
    fl3 = flow3[idx]
    vol_reg = np.clip(a_i / atr_mean[idx] - 1.0, -3.0, 3.0)
    pd_span = np.maximum(pdh[idx] - pdl[idx], a_i)
    pd_pos = np.where(
        np.isfinite(pdh[idx]) & np.isfinite(pdl[idx]),
        np.clip((c[idx] - pdl[idx]) / pd_span - 0.5, -3.0, 3.0),
        0.0,
    )
    fvgb = fvg_bias[idx]
    ew = eng_wick[idx]
    # 8 new high-signal features (16..23)
    e50_200 = np.clip((ema50_f[idx] - ema200_f[idx]) / a_i, -8.0, 8.0)
    d_ema200 = np.clip((c[idx] - ema200_f[idx]) / a_i, -8.0, 8.0)
    d20 = don20[idx]
    d50 = don50[idx]
    sess_n = np.where((hours >= 7) & (hours < 17), 1.0, np.where((hours >= 17) & (hours < 21), 0.0, -1.0))
    mom_acc = np.clip(r4 - r16 * 0.25, -6.0, 6.0)
    rng_exp = np.clip(rng[idx] / a_i - 1.0, -2.0, 4.0)
    vwap_mom = np.clip(np.sign(c[idx] - vwap[idx]) * r4, -6.0, 6.0)

    X = np.column_stack([
        r1, r4, r16, d_ema21, rsi_n, body_n, hour_n, ibs,
        e9_21, e21_50, d_vwap, fl3, vol_reg, pd_pos, fvgb, ew,
        e50_200, d_ema200, d20, d50, sess_n, mom_acc, rng_exp, vwap_mom,
    ]).astype(np.float32)

    # Vectorized Triple-Barrier simulation over next `horizon` bars (conservative SL-first)
    m = len(idx)
    risk = sl_atr * a_i
    tp_dist = tp_atr * a_i
    cost_r = sp[idx] / risk
    entry = c[idx]
    long_r = np.full(m, np.nan, dtype=np.float64)
    short_r = np.full(m, np.nan, dtype=np.float64)
    long_win = np.zeros(m, dtype=bool)
    short_win = np.zeros(m, dtype=bool)
    tp_r = tp_atr / sl_atr

    for step in range(1, horizon + 1):
        j = idx + step
        hj = h[j]
        lj = l[j]
        # Long still open
        open_l = np.isnan(long_r)
        if open_l.any():
            hit_sl = open_l & (lj <= entry - risk)
            hit_tp = open_l & (~hit_sl) & (hj >= entry + tp_dist)
            long_r[hit_sl] = -1.0 - cost_r[hit_sl]
            long_r[hit_tp] = tp_r - cost_r[hit_tp]
            long_win[hit_tp] = True
        # Short still open
        open_s = np.isnan(short_r)
        if open_s.any():
            hit_sl = open_s & (hj >= entry + risk)
            hit_tp = open_s & (~hit_sl) & (lj <= entry - tp_dist)
            short_r[hit_sl] = -1.0 - cost_r[hit_sl]
            short_r[hit_tp] = tp_r - cost_r[hit_tp]
            short_win[hit_tp] = True

    # Time-stop close for remaining
    end_c = c[idx + horizon]
    still_l = np.isnan(long_r)
    long_r[still_l] = (end_c[still_l] - entry[still_l]) / risk[still_l] - cost_r[still_l]
    still_s = np.isnan(short_r)
    short_r[still_s] = (entry[still_s] - end_c[still_s]) / risk[still_s] - cost_r[still_s]

    # Clean triple-barrier class labels:
    # Buy(0) if long cleanly hit TP (or beat +0.5R at expiry) while short did not win
    # Sell(1) if short cleanly hit TP (or beat +0.5R at expiry) while long did not win
    # Flat(2) otherwise (chop / whipsaw)
    buy_ok = (long_win | (long_r > 0.55)) & (~short_win)
    sell_ok = (short_win | (short_r > 0.55)) & (~long_win)
    Y = np.where(buy_ok & ~sell_ok, 0, np.where(sell_ok & ~buy_ok, 1, 2)).astype(np.int32)
    return X, Y, long_r, short_r, cost_r


def read_csv_bars(path: Path, default_spread_frac: float = 0.0001):
    rows = []
    with path.open("r", encoding="utf-8", errors="replace") as f:
        header = f.readline().strip().lower().split(",")
        has_ts_col = "timestamp" in header and "spread_price" in header
        if has_ts_col:
            ti, oi, hi, li, ci = [header.index(k) for k in ("timestamp", "open", "high", "low", "close")]
            vi = header.index("tick_volume") if "tick_volume" in header else -1
            si = header.index("spread_price")
            for line in f:
                p = line.strip().split(",")
                if len(p) <= max(ti, ci, si): continue
                try:
                    t = int(float(p[ti]))
                    o, h, l, c = float(p[oi]), float(p[hi]), float(p[li]), float(p[ci])
                    v = float(p[vi]) if vi >= 0 and p[vi] else 1.0
                    sp = float(p[si])
                except ValueError:
                    continue
                if min(o, h, l, c) <= 0 or h < l: continue
                rows.append((t, o, h, l, c, max(v, 1.0), max(sp, 0.0)))
        else:
            for line in f:
                p = line.strip().split(",")
                if len(p) < 5: continue
                try:
                    if p[0][:1].isdigit() and "-" not in p[0][:5]:
                        t = int(float(p[0]))
                    else:
                        y, m, d = p[0][:10].split("-")
                        t = int(time.mktime((int(y), int(m), int(d), 0, 0, 0, 0, 0, -1)))
                    o, h, l, c = map(float, p[1:5])
                    v = float(p[5]) if len(p) > 5 and p[5] else 1.0
                except ValueError:
                    continue
                if min(o, h, l, c) <= 0 or h < l: continue
                rows.append((t, o, h, l, c, max(v, 1.0), c * default_spread_frac))
    rows.sort(key=lambda r: r[0])
    return rows


def fetch_yahoo(ticker: str):
    now = int(time.time())
    url = f"https://query1.finance.yahoo.com/v8/finance/chart/{urllib.request.quote(ticker)}?period1=0&period2={now}&interval=1d"
    req = urllib.request.Request(url, headers={"User-Agent": "talyon-train/3.0"})
    with urllib.request.urlopen(req, timeout=12) as resp:
        payload = json.loads(resp.read().decode("utf-8", errors="replace"))
    result = payload["chart"]["result"][0]
    ts = result["timestamp"]
    q = result["indicators"]["quote"][0]
    rows = []
    for i, t in enumerate(ts):
        try:
            o, h, l, c = q["open"][i], q["high"][i], q["low"][i], q["close"][i]
            v = q.get("volume", [1.0] * len(ts))[i] or 1.0
        except (KeyError, TypeError, IndexError):
            continue
        if None in (o, h, l, c) or min(o, h, l, c) <= 0: continue
        rows.append((int(t), float(o), float(h), float(l), float(c), max(float(v), 1.0), float(c) * 0.0002))
    rows.sort(key=lambda r: r[0])
    return rows


def predict_2layer(W1, b1, W2, b2, W3, b3, X):
    a1 = np.maximum(0.0, X @ W1.T + b1)
    a2 = np.maximum(0.0, a1 @ W2.T + b2)
    z = a2 @ W3.T + b3
    z -= z.max(axis=1, keepdims=True)
    e = np.exp(z)
    return e / e.sum(axis=1, keepdims=True)


def eval_holdout(W1, b1, W2, b2, W3, b3, X, Y, long_r, short_r, step_bars=12, min_p=0.45, min_gap=0.08):
    P = predict_2layer(W1, b1, W2, b2, W3, b3, X)
    ll = float(-np.log(np.maximum(P[np.arange(len(Y)), Y], 1e-12)).mean())
    acc = float((P.argmax(axis=1) == Y).mean())

    # Evaluate trade simulation across confidence buckets
    def sim_at(p_thr, gap_thr):
        part = np.sort(P, axis=1)
        top = part[:, -1]
        sec = part[:, -2]
        pred = P.argmax(axis=1)
        called = (top >= p_thr) & ((top - sec) >= gap_thr) & (pred != 2)
        calls = wins = 0
        gw = gl = 0.0
        i = 0
        n = len(Y)
        while i < n:
            if called[i]:
                r = float(long_r[i] if pred[i] == 0 else short_r[i])
                calls += 1
                if r > 0:
                    wins += 1
                    gw += r
                else:
                    gl += -r
                i += step_bars
            else:
                i += 1
        pf = gw / gl if gl > 1e-9 else (9.99 if gw > 0 else 0.0)
        return calls, (wins / calls if calls else 0.0), gw - gl, pf

    c45 = sim_at(min_p, min_gap)
    c55 = sim_at(0.55, 0.12)
    return ll, acc, c45, c55


def train_deep_mlp(train_x, train_y, hold_x, hold_y, hold_lr, hold_sr, label: str, epochs: int = 80, wd: float = 0.03, dropout: float = 0.20, step_bars: int = 12):
    mean = train_x.mean(axis=0).astype(np.float64)
    std = np.maximum(train_x.std(axis=0).astype(np.float64), 1e-3)
    Xn = ((train_x - mean) / std).astype(np.float32)
    Hn = ((hold_x - mean) / std).astype(np.float32)

    counts = np.bincount(train_y, minlength=C).astype(np.float64) / len(train_y)
    base_ll = float(-np.log(np.maximum(counts[hold_y], 1e-12)).mean())
    print(f"  {label} class dist: Buy={counts[0]*100:.1f}% Sell={counts[1]*100:.1f}% Flat={counts[2]*100:.1f}% | base_ll={base_ll:.4f}", flush=True)

    rng = np.random.default_rng(42)
    W1 = rng.normal(0.0, math.sqrt(2.0 / F), size=(H1, F)).astype(np.float32)
    b1 = np.zeros(H1, dtype=np.float32)
    W2 = rng.normal(0.0, math.sqrt(2.0 / H1), size=(H2, H1)).astype(np.float32)
    b2 = np.zeros(H2, dtype=np.float32)
    W3 = rng.normal(0.0, math.sqrt(2.0 / H2), size=(C, H2)).astype(np.float32)
    b3 = np.zeros(C, dtype=np.float32)

    params = [W1, b1, W2, b2, W3, b3]
    ms = [np.zeros_like(p) for p in params]
    vs = [np.zeros_like(p) for p in params]
    step = 0
    lr0 = 1.5e-3
    batch = 1024
    best_ll = 1e9
    best_pack = None
    stale = 0
    keep_prob = 1.0 - dropout

    for epoch in range(1, epochs + 1):
        # 3-epoch linear warmup + cosine decay
        if epoch <= 3:
            lr = lr0 * (epoch / 3.0)
        else:
            prog = (epoch - 3) / max(epochs - 3, 1)
            lr = lr0 * (0.04 + 0.96 * 0.5 * (1.0 + math.cos(math.pi * prog)))
        order = rng.permutation(len(Xn))
        for start in range(0, len(order), batch):
            idx = order[start:start + batch]
            xb = Xn[idx]
            yb = train_y[idx]
            bs = len(idx)

            # Forward with inverted dropout
            z1 = xb @ params[0].T + params[1]
            a1 = np.maximum(0.0, z1)
            if dropout > 0:
                m1 = (rng.random(a1.shape, dtype=np.float32) < keep_prob).astype(np.float32) / keep_prob
                a1 *= m1
            z2 = a1 @ params[2].T + params[3]
            a2 = np.maximum(0.0, z2)
            if dropout > 0:
                m2 = (rng.random(a2.shape, dtype=np.float32) < keep_prob).astype(np.float32) / keep_prob
                a2 *= m2
            logits = a2 @ params[4].T + params[5]
            logits -= logits.max(axis=1, keepdims=True)
            p = np.exp(logits)
            p /= p.sum(axis=1, keepdims=True)
            p[np.arange(bs), yb] -= 1.0
            dz3 = p / bs

            gW3 = dz3.T @ a2
            gb3 = dz3.sum(axis=0)
            da2 = dz3 @ params[4]
            if dropout > 0:
                da2 *= m2
            dz2 = da2 * (z2 > 0.0)
            gW2 = dz2.T @ a1
            gb2 = dz2.sum(axis=0)
            da1 = dz2 @ params[2]
            if dropout > 0:
                da1 *= m1
            dz1 = da1 * (z1 > 0.0)
            gW1 = dz1.T @ xb
            gb1 = dz1.sum(axis=0)

            grads = [gW1, gb1, gW2, gb2, gW3, gb3]
            gn = math.sqrt(sum(float(np.sum(g * g)) for g in grads))
            if gn > 5.0:
                s = 5.0 / gn
                grads = [g * s for g in grads]

            step += 1
            bc1 = 1.0 - 0.9 ** step
            bc2 = 1.0 - 0.999 ** step
            for pi in range(6):
                ms[pi] = 0.9 * ms[pi] + 0.1 * grads[pi]
                vs[pi] = 0.999 * vs[pi] + 0.001 * (grads[pi] * grads[pi])
                upd = lr * (ms[pi] / bc1) / (np.sqrt(vs[pi] / bc2) + 1e-8)
                if pi in (0, 2, 4):  # decoupled AdamW decay on weight matrices
                    params[pi] *= (1.0 - lr * wd)
                params[pi] -= upd

        ll, acc, c45, c55 = eval_holdout(*params, Hn, hold_y, hold_lr, hold_sr, step_bars=step_bars)
        if epoch == 1 or epoch % 5 == 0 or ll < best_ll - 1e-4:
            print(
                f"  {label} ep {epoch:>2}/{epochs} | ll={ll:.4f} (d={base_ll-ll:+.4f}) acc={acc*100:.1f}% | "
                f"p>=.45: {c45[0]:>4}t WR={c45[1]*100:.1f}% {c45[2]:>+7.1f}R PF={c45[3]:.2f} | "
                f"p>=.55: {c55[0]:>4}t WR={c55[1]*100:.1f}% {c55[2]:>+7.1f}R PF={c55[3]:.2f}",
                flush=True,
            )
        if ll < best_ll - 1e-5:
            best_ll = ll
            best_pack = ([p.copy() for p in params], ll, acc, c45, c55)
            stale = 0
        else:
            stale += 1
            if stale >= 14 and epoch >= 25:
                print(f"  {label} early stop at epoch {epoch}", flush=True)
                break

    if best_pack is None or not (best_pack[1] < base_ll - 1e-3):
        raise RuntimeError(f"{label} holdout {best_ll:.4f} did not beat base {base_ll:.4f}")

    bp, ll, acc, c45, c55 = best_pack
    W1, b1, W2, b2, W3, b3 = bp
    return {
        "mean": [float(v) for v in mean],
        "std": [float(v) for v in std],
        "weights": [],
        "bias": [],
        "w1": [round(float(v), 6) for v in W1.ravel()],
        "b1": [round(float(v), 6) for v in b1],
        "w2": [round(float(v), 6) for v in W2.ravel()],
        "b2": [round(float(v), 6) for v in b2],
        "w3": [round(float(v), 6) for v in W3.ravel()],
        "b3": [round(float(v), 6) for v in b3],
        "samples": int(len(train_x)),
        "holdout": int(len(hold_x)),
        "holdout_logloss": round(float(ll), 6),
        "baseline_logloss": round(float(base_ll), 6),
        "holdout_accuracy": round(float(acc), 4),
        "holdout_calls": int(c45[0]),
        "holdout_win_rate": round(float(c45[1]), 4),
        "holdout_net_r": round(float(c45[2]), 2),
        "holdout_pf": round(float(c45[3]), 3),
        "holdout_high_conf_calls": int(c55[0]),
        "holdout_high_conf_net_r": round(float(c55[2]), 2),
        "holdout_high_conf_pf": round(float(c55[3]), 3),
        "feature_version": 3,
        "hidden1": H1,
        "hidden2": H2,
        "params": int(H1 * F + H1 + H2 * H1 + H2 + C * H2 + C),
        "profile": label,
        "device": "CPU-BLAS-TripleBarrier-v3",
    }


def split_groups(groups):
    tx, ty, hx, hy, hlr, hsr = [], [], [], [], [], []
    for X, Y, lr_, sr_, _cr in groups:
        if len(X) < 100: continue
        cut = int(len(X) * 0.70)
        tx.append(X[:cut]); ty.append(Y[:cut])
        hx.append(X[cut:]); hy.append(Y[cut:])
        hlr.append(lr_[cut:]); hsr.append(sr_[cut:])
    return (
        np.concatenate(tx), np.concatenate(ty),
        np.concatenate(hx), np.concatenate(hy),
        np.concatenate(hlr), np.concatenate(hsr),
    )


def train_swing():
    groups, used = [], []
    for name in PROMOTED_H1:
        p = BARS / f"{name}_h1_broker_time.csv"
        if not p.exists(): continue
        bars = read_csv_bars(p)
        g = compute_features_and_triple_barrier(bars, horizon=16, sl_atr=1.5, tp_atr=2.0)
        print(f"swing {name.upper()} H1: bars={len(bars)} labelled={len(g[0])}", flush=True)
        groups.append(g); used.append(name.upper())
    for name in PROMOTED_D1:
        p = BARS / f"{name}_d1_broker_time.csv"
        if not p.exists(): continue
        bars = read_csv_bars(p)
        g = compute_features_and_triple_barrier(bars, horizon=12, sl_atr=1.5, tp_atr=2.0)
        print(f"swing {name.upper()} D1: bars={len(bars)} labelled={len(g[0])}", flush=True)
        groups.append(g); used.append(f"{name.upper()}_D1")
    for sym, ticker in YAHOO_FILL.items():
        try:
            bars = fetch_yahoo(ticker)
            g = compute_features_and_triple_barrier(bars, horizon=12, sl_atr=1.5, tp_atr=2.0)
            if len(g[0]) >= 100:
                print(f"swing {sym} yahoo: bars={len(bars)} labelled={len(g[0])}", flush=True)
                groups.append(g); used.append(sym)
        except Exception as e:
            print(f"swing {sym} yahoo skipped: {e}", flush=True)
    tx, ty, hx, hy, hlr, hsr = split_groups(groups)
    print(f"swing pool: train={len(tx)} holdout={len(hx)} ({len(used)} series)", flush=True)
    model = train_deep_mlp(tx, ty, hx, hy, hlr, hsr, "swing", epochs=80, wd=0.04, dropout=0.25, step_bars=12)
    model["symbols"] = used
    model["note"] = "24-feature 2-layer Triple-Barrier MLP (1.5 ATR SL / 2.0 ATR TP, 16-bar H1 horizon)."
    (OUT / "swing.json").write_text(json.dumps(model), encoding="utf-8")
    print(f"SAVED swing.json | ll={model['holdout_logloss']:.4f}<{model['baseline_logloss']:.4f} | PF@0.45={model['holdout_pf']:.2f} ({model['holdout_calls']}t) | PF@0.55={model['holdout_high_conf_pf']:.2f} ({model['holdout_high_conf_calls']}t)", flush=True)


def train_scalp():
    groups, used = [], []
    # Real-spread M5 archives with realistic scalp TP/SL triple barrier (1.8 ATR SL, 2.7 ATR TP = 1.5R, 16 bars = 80m)
    for sym, fname, extra in [("XAUUSD", "xauusd_m5.csv", 0.07), ("BTCUSD", "btcusd_m5.csv", 2.0)]:
        p = DATA / fname
        if not p.exists(): continue
        bars = read_csv_bars(p)
        g = compute_features_and_triple_barrier(bars, horizon=16, sl_atr=1.8, tp_atr=2.7, extra_cost=extra)
        print(f"scalp {sym} M5: bars={len(bars)} labelled={len(g[0])}", flush=True)
        groups.append(g); used.append(f"{sym}_M5")
    tx, ty, hx, hy, hlr, hsr = split_groups(groups)
    print(f"scalp pool: train={len(tx)} holdout={len(hx)} ({len(used)} series)", flush=True)
    model = train_deep_mlp(tx, ty, hx, hy, hlr, hsr, "scalp", epochs=80, wd=0.09, dropout=0.35, step_bars=12)
    model["symbols"] = used
    model["note"] = "24-feature 2-layer Triple-Barrier M5 Scalp MLP (1.8 ATR SL / 2.7 ATR TP = 1.5R, 16-bar/80m horizon, real per-bar spread)."
    (OUT / "scalp.json").write_text(json.dumps(model), encoding="utf-8")
    print(f"SAVED scalp.json | ll={model['holdout_logloss']:.4f}<{model['baseline_logloss']:.4f} | PF@0.45={model['holdout_pf']:.2f} ({model['holdout_calls']}t) | PF@0.55={model['holdout_high_conf_pf']:.2f} ({model['holdout_high_conf_calls']}t)", flush=True)


def main():
    only = sys.argv[1] if len(sys.argv) > 1 else "all"
    OUT.mkdir(parents=True, exist_ok=True)
    if only in ("all", "swing"):
        train_swing()
    if only in ("all", "scalp"):
        train_scalp()


if __name__ == "__main__":
    main()
