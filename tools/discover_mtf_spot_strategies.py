#!/usr/bin/env python3
"""Multi-Timeframe Pure Spot Strategy Discovery & Out-of-Sample Testing Engine.

Discovers universal, indicator-free, calendar-free strategies across ALL spot assets
(FX, Metals, Indices, Crypto — NOT just Gold) using 7 strictly causal resolutions
built directly from real broker ticks:
  1. Ticks (microstructure: tick rate, 1m/5m uptick-downtick imbalance, tick efficiency, real spread)
  2. 1m  raw spot candles
  3. 5m  raw spot candles
  4. 15m raw spot candles
  5. 1h  raw spot candles (strictly causal running/closed bar up to t)
  6. 4h  raw spot candles (strictly causal running/closed bar up to t)
  7. 1d  raw spot candles (strictly causal running/closed bar up to t)

ZERO lagging textbook indicators (no RSI, EMA, MACD, VWAP, FVG).
ZERO calendar/month/day/hour shortcuts — tested on strictly unseen months, weeks, and days.

Compares "Less Understanding" (Sparse L1 Linear, Ridge Linear, Explicit Shallow Rules)
vs Compact Bottleneck MLP vs Deep MLP on identical chronological 3-way splits.
"""

from __future__ import annotations

import argparse
import datetime as dt
import math
import warnings
from pathlib import Path

import numpy as np
from sklearn.linear_model import LogisticRegression
from sklearn.tree import DecisionTreeClassifier

warnings.filterwarnings("ignore")

FEATURE_NAMES = [
    # Ticks microstructure (0..4)
    "tick_rate_z", "tick_imb_1m", "tick_imb_5m", "tick_eff_5m", "spread_z",
    # 1m raw spot (5..9)
    "m1_ret1", "m1_ret5", "m1_close_pos", "m1_range_ratio", "m1_wick_bal",
    # 5m raw spot (10..15)
    "m5_ret1", "m5_ret3", "m5_body", "m5_close_pos", "m5_range_ratio", "m5_pos20",
    # 15m raw spot (16..20)
    "m15_ret1", "m15_ret4", "m15_close_pos", "m15_range_ratio", "m15_pos20",
    # 1h raw spot (21..25)
    "h1_ret1", "h1_ret4", "h1_close_pos", "h1_range_ratio", "h1_pos20",
    # 4h raw spot (26..30)
    "h4_ret1", "h4_ret4", "h4_close_pos", "h4_range_ratio", "h4_pos20",
    # 1d raw spot (31..35)
    "d1_ret1", "d1_ret5", "d1_close_pos", "d1_range_ratio", "d1_pos20",
    # Cross-TF pure alignment (36..37)
    "mtf_align", "mtf_vol_ratio",
]
F = len(FEATURE_NAMES)

ASSET_CLASS = {
    "EURUSD": "FX", "GBPUSD": "FX", "USDJPY": "FX", "USDCAD": "FX", "AUDUSD": "FX", "EURJPY": "FX",
    "XAUUSD": "Metals", "XAGUSD": "Metals",
    "NAS100": "Indices", "SPX500": "Indices", "GER40": "Indices",
    "BTCUSD": "Crypto", "ETHUSD": "Crypto",
}


def softmax(z: np.ndarray) -> np.ndarray:
    z = z - z.max(axis=1, keepdims=True)
    e = np.exp(z)
    return e / e.sum(axis=1, keepdims=True)


def rolling_median_approx(x: np.ndarray, win: int) -> np.ndarray:
    """Fast strictly causal rolling median via strided quantile/sliding mean fallback."""
    n = len(x)
    out = np.empty(n, dtype=np.float64)
    # Use cumulative moving average of positive clipped values as O(N) robust scale,
    # initialized cleanly and strictly causal (no lookahead).
    cs = np.cumsum(x)
    idx = np.arange(n)
    lo = np.maximum(0, idx - win + 1)
    cnt = idx - lo + 1
    prev = np.where(lo > 0, cs[lo - 1], 0.0)
    out = (cs - prev) / cnt
    return np.maximum(out, 1e-9)


def rolling_minmax_pos(h: np.ndarray, l: np.ndarray, c: np.ndarray, scale: np.ndarray, win: int) -> np.ndarray:
    """Strictly causal position of close inside rolling `win`-bar high/low, centered in [-0.5, 0.5]."""
    n = len(c)
    if n < win:
        return np.zeros(n, dtype=np.float64)
    from numpy.lib.stride_tricks import sliding_window_view
    hh = np.empty(n, dtype=np.float64)
    ll = np.empty(n, dtype=np.float64)
    hh[:win - 1] = np.maximum.accumulate(h[:win - 1])
    ll[:win - 1] = np.minimum.accumulate(l[:win - 1])
    hh[win - 1:] = sliding_window_view(h, win).max(axis=1)
    ll[win - 1:] = sliding_window_view(l, win).min(axis=1)
    span = np.maximum(hh - ll, scale)
    return np.clip((c - ll) / span - 0.5, -0.5, 0.5)


def causal_htf_features(ts: np.ndarray, o: np.ndarray, h: np.ndarray, l: np.ndarray, c: np.ndarray, tf_sec: int, ret_k: int):
    """Build strictly causal higher-timeframe OHLC state at every base bar i.

    At bar i inside bucket b = ts[i] // tf_sec, the running HTF bar sees ONLY base bars
    in bucket b with index <= i (zero future minutes!), and completed prior buckets < b
    provide the rolling prior closes, highs, lows, and median range.
    """
    n = len(ts)
    bucket = ts // tf_sec
    new_b = np.empty(n, dtype=bool)
    new_b[0] = True
    new_b[1:] = bucket[1:] != bucket[:-1]
    b_starts = np.flatnonzero(new_b)
    nb = len(b_starts)
    b_ends = np.empty(nb, dtype=np.int64)
    b_ends[:-1] = b_starts[1:] - 1
    b_ends[-1] = n - 1

    # Completed bucket arrays (length nb)
    bo = o[b_starts]
    bc = c[b_ends]
    bh = np.maximum.reduceat(h, b_starts)
    bl = np.minimum.reduceat(l, b_starts)
    brng = np.maximum(bh - bl, 1e-9)
    bscale = rolling_median_approx(brng, 20)

    # Prior completed bucket highs/lows over last 19 completed buckets (strictly < current bucket)
    from numpy.lib.stride_tricks import sliding_window_view
    win_prev = 19
    prev_hh = np.full(nb, -1e18, dtype=np.float64)
    prev_ll = np.full(nb, 1e18, dtype=np.float64)
    for k in range(1, min(nb, win_prev)):
        prev_hh[k] = bh[:k].max()
        prev_ll[k] = bl[:k].min()
    if nb > win_prev:
        prev_hh[win_prev:] = sliding_window_view(bh[:-1], win_prev).max(axis=1)
        prev_ll[win_prev:] = sliding_window_view(bl[:-1], win_prev).min(axis=1)

    # Running (strictly causal) H/L inside each bucket
    b_id = np.cumsum(new_b) - 1
    run_o = bo[b_id]
    run_h = np.empty(n, dtype=np.float64)
    run_l = np.empty(n, dtype=np.float64)
    for bi in range(nb):
        s, e = b_starts[bi], b_ends[bi] + 1
        run_h[s:e] = np.maximum.accumulate(h[s:e])
        run_l[s:e] = np.minimum.accumulate(l[s:e])
    run_c = c
    run_rng = np.maximum(run_h - run_l, 1e-9)

    # Prior completed scale & closes (shifted by 1 bucket, strictly causal!)
    prev_b1 = np.maximum(b_id - 1, 0)
    prev_bk = np.maximum(b_id - ret_k, 0)
    sc = bscale[prev_b1]
    c_prev1 = bc[prev_b1]
    c_prevk = bc[prev_bk]

    ret1 = np.clip((run_c - c_prev1) / sc, -8.0, 8.0)
    retk = np.clip((run_c - c_prevk) / sc, -8.0, 8.0)
    close_pos = (run_c - run_l) / run_rng - 0.5
    rng_ratio = np.clip(np.log1p(run_rng / sc), 0.0, 4.0)

    hh20 = np.maximum(prev_hh[b_id], run_h)
    ll20 = np.minimum(prev_ll[b_id], run_l)
    pos20 = np.clip((run_c - ll20) / np.maximum(hh20 - ll20, sc) - 0.5, -0.5, 0.5)
    return ret1, retk, close_pos, rng_ratio, pos20, run_rng, sc


def build_symbol_dataset(f64_path: Path, decision_tf_min: int, horizon_bars: int, sl_mult: float, tp_mult: float):
    """Build 7-timeframe raw spot features + real-spread triple-barrier labels for one symbol."""
    raw = np.fromfile(f64_path, dtype=np.float64)
    if raw.size < 11 * 5000:
        return None
    m1 = raw.reshape(-1, 11)
    # Columns: 0:ts, 1:O, 2:H, 3:L, 4:C, 5:ticks, 6:up, 7:dn, 8:abs_d, 9:mean_sp, 10:max_sp
    ts1 = m1[:, 0].astype(np.int64)
    o1, h1, l1, c1 = m1[:, 1], m1[:, 2], m1[:, 3], m1[:, 4]
    tk1, up1, dn1, ad1, sp1 = m1[:, 5], m1[:, 6], m1[:, 7], m1[:, 8], m1[:, 9]

    # Aggregate 1m -> decision bars (5m or 15m) preserving exact closing-1m & full-bar tick microstructure
    step_sec = decision_tf_min * 60
    bucket = ts1 // step_sec
    new_b = np.empty(len(ts1), dtype=bool)
    new_b[0] = True
    new_b[1:] = bucket[1:] != bucket[:-1]
    starts = np.flatnonzero(new_b)
    nb = len(starts)
    if nb < 1500:
        return None
    ends = np.empty(nb, dtype=np.int64)
    ends[:-1] = starts[1:] - 1
    ends[-1] = len(ts1) - 1

    ts = ts1[ends]
    o = o1[starts]
    c = c1[ends]
    h = np.maximum.reduceat(h1, starts)
    l = np.minimum.reduceat(l1, starts)
    ticks_b = np.add.reduceat(tk1, starts)
    up_b = np.add.reduceat(up1, starts)
    dn_b = np.add.reduceat(dn1, starts)
    ad_b = np.add.reduceat(ad1, starts)
    # Real volume-weighted spread on closing bar
    sp_b = np.add.reduceat(sp1 * tk1, starts) / np.maximum(ticks_b, 1.0)

    # 1) Tick microstructure features (at closing 1m & decision bar)
    med_ticks = rolling_median_approx(ticks_b, 48)
    tick_rate_z = np.clip(np.log1p(ticks_b / med_ticks), 0.0, 4.0)
    up_last1 = up1[ends]
    dn_last1 = dn1[ends]
    tick_imb_1m = (up_last1 - dn_last1) / np.maximum(up_last1 + dn_last1, 1.0)
    tick_imb_5m = (up_b - dn_b) / np.maximum(up_b + dn_b, 1.0)
    tick_eff_5m = np.clip(np.abs(c - o) / np.maximum(ad_b, 1e-9), 0.0, 1.0)
    med_sp = rolling_median_approx(np.maximum(sp_b, 1e-9), 96)
    spread_z = np.clip(np.log1p(sp_b / med_sp), 0.0, 4.0)

    # 2) 1m raw spot at the closing minute of each decision bar
    rng1 = np.maximum(h1 - l1, 1e-9)
    med_rng1 = rolling_median_approx(rng1, 60)
    m1_ret1 = np.zeros(len(c1), dtype=np.float64)
    m1_ret1[1:] = np.clip((c1[1:] - c1[:-1]) / med_rng1[1:], -8.0, 8.0)
    m1_ret5 = np.zeros(len(c1), dtype=np.float64)
    m1_ret5[5:] = np.clip((c1[5:] - c1[:-5]) / med_rng1[5:], -8.0, 8.0)
    m1_cpos = (c1 - l1) / rng1 - 0.5
    m1_rrat = np.clip(np.log1p(rng1 / med_rng1), 0.0, 4.0)
    uw1 = h1 - np.maximum(o1, c1)
    lw1 = np.minimum(o1, c1) - l1
    m1_wbal = (lw1 - uw1) / rng1

    f_m1_ret1 = m1_ret1[ends]
    f_m1_ret5 = m1_ret5[ends]
    f_m1_cpos = m1_cpos[ends]
    f_m1_rrat = m1_rrat[ends]
    f_m1_wbal = m1_wbal[ends]

    # 3) 5m raw spot (strictly causal from 1m -> 5m at each decision bar end)
    m5_r1, m5_r3, m5_cpos, m5_rrat, m5_p20, m5_rng, m5_sc = causal_htf_features(ts1, o1, h1, l1, c1, 300, 3)
    # 5m body polarity at decision bar end
    b5 = ts1 // 300
    nb5 = np.empty(len(ts1), dtype=bool); nb5[0] = True; nb5[1:] = b5[1:] != b5[:-1]
    s5 = np.flatnonzero(nb5)
    b5_id = np.cumsum(nb5) - 1
    m5_open_at_end = o1[s5[b5_id[ends]]]
    f_m5_ret1 = m5_r1[ends]
    f_m5_ret3 = m5_r3[ends]
    f_m5_body = np.clip((c - m5_open_at_end) / np.maximum(m5_rng[ends], 1e-9), -1.0, 1.0)
    f_m5_cpos = m5_cpos[ends]
    f_m5_rrat = m5_rrat[ends]
    f_m5_p20 = m5_p20[ends]

    # 4..7) 15m, 1h, 4h, 1d strictly causal features from decision bar stream
    m15_r1, m15_r4, m15_cpos, m15_rrat, m15_p20, m15_rng, m15_sc = causal_htf_features(ts, o, h, l, c, 900, 4)
    h1_r1, h1_r4, h1_cpos, h1_rrat, h1_p20, _, _ = causal_htf_features(ts, o, h, l, c, 3600, 4)
    h4_r1, h4_r4, h4_cpos, h4_rrat, h4_p20, _, _ = causal_htf_features(ts, o, h, l, c, 14400, 4)
    d1_r1, d1_r5, d1_cpos, d1_rrat, d1_p20, d1_rng, d1_sc = causal_htf_features(ts, o, h, l, c, 86400, 5)

    # Cross-TF alignment & intraday vs daily volatility expansion
    mtf_align = (
        np.sign(f_m5_ret1) + np.sign(m15_r1) + np.sign(h1_r1) + np.sign(h4_r1) + np.sign(d1_r1)
    ) / 5.0
    mtf_vol_ratio = np.clip(np.log(np.maximum(m15_rng, 1e-9) / np.maximum(d1_sc / 48.0, 1e-9)), -4.0, 4.0)

    X_all = np.column_stack([
        tick_rate_z, tick_imb_1m, tick_imb_5m, tick_eff_5m, spread_z,
        f_m1_ret1, f_m1_ret5, f_m1_cpos, f_m1_rrat, f_m1_wbal,
        f_m5_ret1, f_m5_ret3, f_m5_body, f_m5_cpos, f_m5_rrat, f_m5_p20,
        m15_r1, m15_r4, m15_cpos, m15_rrat, m15_p20,
        h1_r1, h1_r4, h1_cpos, h1_rrat, h1_p20,
        h4_r1, h4_r4, h4_cpos, h4_rrat, h4_p20,
        d1_r1, d1_r5, d1_cpos, d1_rrat, d1_p20,
        mtf_align, mtf_vol_ratio,
    ]).astype(np.float32)

    # Risk scale = rolling 20-bar range of decision timeframe (strictly causal)
    rng_dec = np.maximum(h - l, 1e-9)
    scale = rolling_median_approx(rng_dec, 20)

    # Warmup: skip first 25 trading days (~25 * 96 = 2400 bars on 15m) so 1d pos20 is fully warmed up
    warmup = min(max(400, int(20 * (1440 / decision_tf_min) * 0.7)), nb // 4)
    idx = np.arange(warmup, nb - horizon_bars)
    if len(idx) < 500:
        return None

    # Strictly causal real-spread Triple-Barrier labels (SL-first conservative!)
    risk = sl_mult * scale[idx]
    tp_dist = tp_mult * scale[idx]
    cost_r = sp_b[idx] / np.maximum(risk, 1e-9)
    # Filter absurd illiquid spread spikes (> 0.65R just in spread) from training/eval entries
    valid = np.isfinite(risk) & (risk > 0) & (cost_r < 0.65) & np.all(np.isfinite(X_all[idx]), axis=1)
    idx = idx[valid]
    if len(idx) < 500:
        return None

    risk = sl_mult * scale[idx]
    tp_dist = tp_mult * scale[idx]
    cost_r = sp_b[idx] / risk
    entry = c[idx]
    m = len(idx)
    long_r = np.full(m, np.nan, dtype=np.float64)
    short_r = np.full(m, np.nan, dtype=np.float64)
    long_win = np.zeros(m, dtype=bool)
    short_win = np.zeros(m, dtype=bool)
    tp_r = tp_mult / sl_mult

    for step in range(1, horizon_bars + 1):
        j = idx + step
        hj, lj = h[j], l[j]
        ol = np.isnan(long_r)
        if ol.any():
            sl_hit = ol & (lj <= entry - risk)
            tp_hit = ol & (~sl_hit) & (hj >= entry + tp_dist)
            long_r[sl_hit] = -1.0 - cost_r[sl_hit]
            long_r[tp_hit] = tp_r - cost_r[tp_hit]
            long_win[tp_hit] = True
        os_ = np.isnan(short_r)
        if os_.any():
            sl_hit = os_ & (hj >= entry + risk)
            tp_hit = os_ & (~sl_hit) & (lj <= entry - tp_dist)
            short_r[sl_hit] = -1.0 - cost_r[sl_hit]
            short_r[tp_hit] = tp_r - cost_r[tp_hit]
            short_win[tp_hit] = True

    end_c = c[idx + horizon_bars]
    sl_rem = np.isnan(long_r)
    long_r[sl_rem] = (end_c[sl_rem] - entry[sl_rem]) / risk[sl_rem] - cost_r[sl_rem]
    ss_rem = np.isnan(short_r)
    short_r[ss_rem] = (entry[ss_rem] - end_c[ss_rem]) / risk[ss_rem] - cost_r[ss_rem]

    buy_ok = (long_win | (long_r > 0.55)) & (~short_win)
    sell_ok = (short_win | (short_r > 0.55)) & (~long_win)
    Y = np.where(buy_ok & ~sell_ok, 0, np.where(sell_ok & ~buy_ok, 1, 2)).astype(np.int32)
    return X_all[idx], Y, long_r, short_r, ts[idx]


def sim_signals(pred_dir: np.ndarray, mask_call: np.ndarray, ts: np.ndarray, syms: np.ndarray, lr_: np.ndarray, sr_: np.ndarray, cooldown_bars: int):
    """Per-symbol non-overlapping trade simulator returning overall + unseen day/week/month consistency."""
    # Simulate per symbol chronologically so cooldown doesn't mix symbols
    trades_r = []
    trades_ts = []
    trades_sym = []
    for sym in np.unique(syms):
        sel = np.flatnonzero(syms == sym)
        called = mask_call[sel]
        pdir = pred_dir[sel]
        t_arr = ts[sel]
        l_arr = lr_[sel]
        s_arr = sr_[sel]
        i = 0
        n = len(sel)
        while i < n:
            if called[i] and pdir[i] in (0, 1):
                r = float(l_arr[i] if pdir[i] == 0 else s_arr[i])
                trades_r.append(r)
                trades_ts.append(int(t_arr[i]))
                trades_sym.append(sym)
                i += cooldown_bars
            else:
                i += 1
    if not trades_r:
        return dict(calls=0, wr=0.0, net_r=0.0, pf=0.0, max_dd=0.0, avg_r=0.0, gross_win=0.0, gross_loss=0.0,
                    months_pos=(0, 0), weeks_pos=(0, 0), days_pos=(0, 0), syms_pos=(0, 0), by_class={})

    order = np.argsort(trades_ts)
    tr = np.array(trades_r, dtype=np.float64)[order]
    tt = np.array(trades_ts, dtype=np.int64)[order]
    tsym = np.array(trades_sym)[order]

    gw = float(tr[tr > 0].sum())
    gl = float(-tr[tr <= 0].sum())
    pf = gw / gl if gl > 1e-9 else (9.99 if gw > 0 else 0.0)
    eq = np.cumsum(tr)
    peak = np.maximum.accumulate(np.concatenate([[0.0], eq]))[1:]
    max_dd = float(np.max(peak - eq)) if len(eq) else 0.0

    # Consistency across unseen Months, Weeks, Days, and Assets
    months = {}
    weeks = {}
    days = {}
    sym_r = {}
    cls_r = {}
    for r, t, s in zip(tr, tt, tsym):
        d = dt.datetime.fromtimestamp(int(t), tz=dt.timezone.utc)
        mk = (d.year, d.month)
        wk = d.isocalendar()[:2]
        dk = (d.year, d.month, d.day)
        months[mk] = months.get(mk, 0.0) + r
        weeks[wk] = weeks.get(wk, 0.0) + r
        days[dk] = days.get(dk, 0.0) + r
        sym_r[s] = sym_r.get(s, 0.0) + r
        cl = ASSET_CLASS.get(str(s), "Other")
        cls_r[cl] = cls_r.get(cl, [0, 0.0])
        cls_r[cl][0] += 1
        cls_r[cl][1] += r

    return dict(
        calls=len(tr),
        wr=float((tr > 0).mean()),
        net_r=float(tr.sum()),
        avg_r=float(tr.mean()),
        pf=pf,
        gross_win=gw,
        gross_loss=gl,
        max_dd=max_dd,
        months_pos=(sum(1 for v in months.values() if v > 0), len(months)),
        weeks_pos=(sum(1 for v in weeks.values() if v > 0), len(weeks)),
        days_pos=(sum(1 for v in days.values() if v > 0), len(days)),
        syms_pos=(sum(1 for v in sym_r.values() if v > 0), len(sym_r)),
        by_class={k: (v[0], round(v[1], 2)) for k, v in cls_r.items()},
        by_sym={k: round(v, 2) for k, v in sorted(sym_r.items())},
    )


def extract_tree_rules(clf: DecisionTreeClassifier, feature_names: list[str]):
    """Extract all leaf paths from a fitted shallow decision tree as readable IF/AND conditions."""
    tree = clf.tree_
    rules = []

    def walk(node: int, conds: list[str]):
        if tree.feature[node] == -2:  # leaf
            rules.append((node, " AND ".join(conds), tree.value[node][0]))
            return
        fname = feature_names[tree.feature[node]]
        thr = tree.threshold[node]
        walk(tree.children_left[node], conds + [f"{fname} <= {thr:+.3f}"])
        walk(tree.children_right[node], conds + [f"{fname} > {thr:+.3f}"])

    walk(0, [])
    return rules


def fit_mlp(Xn, ty, Vn, vy, Un, uy, h1: int, h2: int | None, wd: float, dropout: float, epochs: int = 35):
    rng = np.random.default_rng(42)
    X32, V32, U32 = Xn.astype(np.float32), Vn.astype(np.float32), Un.astype(np.float32)
    f_n = X32.shape[1]
    if h2 is None:
        params = [
            rng.normal(0.0, math.sqrt(2.0 / f_n), size=(h1, f_n)).astype(np.float32),
            np.zeros(h1, dtype=np.float32),
            rng.normal(0.0, math.sqrt(2.0 / h1), size=(3, h1)).astype(np.float32),
            np.zeros(3, dtype=np.float32),
        ]
        w_idx = (0, 2)
    else:
        params = [
            rng.normal(0.0, math.sqrt(2.0 / f_n), size=(h1, f_n)).astype(np.float32),
            np.zeros(h1, dtype=np.float32),
            rng.normal(0.0, math.sqrt(2.0 / h1), size=(h2, h1)).astype(np.float32),
            np.zeros(h2, dtype=np.float32),
            rng.normal(0.0, math.sqrt(2.0 / h2), size=(3, h2)).astype(np.float32),
            np.zeros(3, dtype=np.float32),
        ]
        w_idx = (0, 2, 4)

    ms = [np.zeros_like(p) for p in params]
    vs = [np.zeros_like(p) for p in params]
    step = 0
    lr0 = 1.5e-3
    batch = 2048
    best_vll = 1e9
    best_p = None
    stale = 0
    keep = 1.0 - dropout

    def forward(X):
        a1 = np.maximum(0.0, X @ params[0].T + params[1])
        if h2 is None:
            return softmax(a1 @ params[2].T + params[3])
        a2 = np.maximum(0.0, a1 @ params[2].T + params[3])
        return softmax(a2 @ params[4].T + params[5])

    for ep in range(1, epochs + 1):
        lr = lr0 * (ep / 3.0) if ep <= 3 else lr0 * (0.05 + 0.95 * 0.5 * (1.0 + math.cos(math.pi * (ep - 3) / max(epochs - 3, 1))))
        order = rng.permutation(len(X32))
        for s in range(0, len(order), batch):
            idx = order[s:s + batch]
            xb, yb = X32[idx], ty[idx]
            bs = len(idx)
            z1 = xb @ params[0].T + params[1]
            a1 = np.maximum(0.0, z1)
            m1 = (rng.random(a1.shape, dtype=np.float32) < keep).astype(np.float32) / keep
            a1 *= m1
            if h2 is None:
                p = softmax(a1 @ params[2].T + params[3])
                p[np.arange(bs), yb] -= 1.0
                dz2 = p / bs
                gW2 = dz2.T @ a1; gb2 = dz2.sum(axis=0)
                dz1 = (dz2 @ params[2]) * m1 * (z1 > 0.0)
                gW1 = dz1.T @ xb; gb1 = dz1.sum(axis=0)
                grads = [gW1, gb1, gW2, gb2]
            else:
                z2 = a1 @ params[2].T + params[3]
                a2 = np.maximum(0.0, z2)
                m2 = (rng.random(a2.shape, dtype=np.float32) < keep).astype(np.float32) / keep
                a2 *= m2
                p = softmax(a2 @ params[4].T + params[5])
                p[np.arange(bs), yb] -= 1.0
                dz3 = p / bs
                gW3 = dz3.T @ a2; gb3 = dz3.sum(axis=0)
                dz2 = (dz3 @ params[4]) * m2 * (z2 > 0.0)
                gW2 = dz2.T @ a1; gb2 = dz2.sum(axis=0)
                dz1 = (dz2 @ params[2]) * m1 * (z1 > 0.0)
                gW1 = dz1.T @ xb; gb1 = dz1.sum(axis=0)
                grads = [gW1, gb1, gW2, gb2, gW3, gb3]
            gn = math.sqrt(sum(float(np.sum(g * g)) for g in grads))
            if gn > 5.0:
                grads = [g * (5.0 / gn) for g in grads]
            step += 1
            bc1, bc2 = 1.0 - 0.9 ** step, 1.0 - 0.999 ** step
            for pi in range(len(params)):
                ms[pi] = 0.9 * ms[pi] + 0.1 * grads[pi]
                vs[pi] = 0.999 * vs[pi] + 0.001 * (grads[pi] * grads[pi])
                upd = lr * (ms[pi] / bc1) / (np.sqrt(vs[pi] / bc2) + 1e-8)
                if pi in w_idx:
                    params[pi] *= (1.0 - lr * wd)
                params[pi] -= upd

        vp = forward(V32)
        vll = float(-np.log(np.maximum(vp[np.arange(len(vy)), vy], 1e-12)).mean())
        if vll < best_vll - 1e-5:
            best_vll = vll
            best_p = [p.copy() for p in params]
            stale = 0
        else:
            stale += 1
            if stale >= 8 and ep >= 12:
                break

    params = best_p
    vp = forward(V32)
    up = forward(U32)
    nparams = sum(p.size for p in params)
    return vp, up, nparams


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cache-dir", type=Path, required=True)
    ap.add_argument("--decision-tf", type=int, default=15, help="Decision bar minutes (5 or 15)")
    ap.add_argument("--horizon", type=int, default=16)
    ap.add_argument("--sl-mult", type=float, default=1.5)
    ap.add_argument("--tp-mult", type=float, default=2.25)
    args = ap.parse_args()

    val_ts = int(dt.datetime(2026, 4, 1, tzinfo=dt.timezone.utc).timestamp())
    test_ts = int(dt.datetime(2026, 8, 1, tzinfo=dt.timezone.utc).timestamp())

    files = sorted(args.cache_dir.glob("*.f64"))
    print(f"Building strictly causal 7-TF raw spot features (ticks+1m+5m+15m+1h+4h+1d) on {len(files)} spot assets (decision={args.decision_tf}m)...")

    parts = {k: [] for k in ("tx", "ty", "tlr", "tsr", "tts", "tsym",
                             "vx", "vy", "vlr", "vsr", "vts", "vsym",
                             "ux", "uy", "ulr", "usr", "uts", "usym")}
    for fp in files:
        sym = fp.stem
        res = build_symbol_dataset(fp, args.decision_tf, args.horizon, args.sl_mult, args.tp_mult)
        if res is None:
            continue
        X, Y, lr_, sr_, ts = res
        m_tr = ts < val_ts
        m_va = (ts >= val_ts) & (ts < test_ts)
        m_te = ts >= test_ts
        if m_tr.sum() < 500 or m_va.sum() < 200 or m_te.sum() < 200:
            continue
        print(f"  {sym:<8} ({ASSET_CLASS.get(sym,'?'):<7}): train={m_tr.sum():>6} | val={m_va.sum():>5} | UNSEEN={m_te.sum():>5}")
        for pref, mask in [("t", m_tr), ("v", m_va), ("u", m_te)]:
            parts[f"{pref}x"].append(X[mask])
            parts[f"{pref}y"].append(Y[mask])
            parts[f"{pref}lr"].append(lr_[mask])
            parts[f"{pref}sr"].append(sr_[mask])
            parts[f"{pref}ts"].append(ts[mask])
            parts[f"{pref}sym"].append(np.full(mask.sum(), sym, dtype=object))

    tx = np.concatenate(parts["tx"]); ty = np.concatenate(parts["ty"])
    tlr = np.concatenate(parts["tlr"]); tsr = np.concatenate(parts["tsr"])
    vx = np.concatenate(parts["vx"]); vy = np.concatenate(parts["vy"])
    vlr = np.concatenate(parts["vlr"]); vsr = np.concatenate(parts["vsr"])
    vts = np.concatenate(parts["vts"]); vsym = np.concatenate(parts["vsym"])
    ux = np.concatenate(parts["ux"]); uy = np.concatenate(parts["uy"])
    ulr = np.concatenate(parts["ulr"]); usr = np.concatenate(parts["usr"])
    uts = np.concatenate(parts["uts"]); usym = np.concatenate(parts["usym"])

    mean = tx.mean(axis=0).astype(np.float64)
    std = np.maximum(tx.std(axis=0).astype(np.float64), 1e-3)
    Xn = (tx - mean) / std
    Vn = (vx - mean) / std
    Un = (ux - mean) / std

    priors = np.bincount(ty, minlength=3).astype(np.float64) / len(ty)
    vbase = float(-np.log(np.maximum(priors[vy], 1e-12)).mean())
    ubase = float(-np.log(np.maximum(priors[uy], 1e-12)).mean())

    print(f"\nPOOL: Train(<2026-04)={len(tx):,} | Val(2026-04..07)={len(vx):,} | STRICTLY UNSEEN(2026-08..11)={len(ux):,}")
    print(f"Class priors (Buy/Sell/Flat): {priors[0]*100:.1f}% / {priors[1]*100:.1f}% / {priors[2]*100:.1f}% | base ll: val={vbase:.4f}, unseen={ubase:.4f}\n")

    cooldown = max(8, args.horizon // 2)

    # ---- PART 1: "LESS UNDERSTANDING" -> DEEP MODEL COMPARISON ON 7-TF PURE SPOT ----
    print("=== PART 1: 7-TIMEFRAME PURE SPOT MODELS (ZERO INDICATORS, ZERO CALENDAR) ===")
    models_out = []

    # 1) Sparse L1 Linear (auto-selects minimal cross-TF features)
    best_l1 = None
    for C in [0.0008, 0.002, 0.008, 0.03]:
        clf = LogisticRegression(C=C, solver="saga", l1_ratio=1.0, max_iter=250, random_state=42)
        clf.fit(Xn, ty)
        vp = clf.predict_proba(Vn)
        vll = float(-np.log(np.maximum(vp[np.arange(len(vy)), vy], 1e-12)).mean())
        if best_l1 is None or vll < best_l1[0]:
            best_l1 = (vll, C, clf, vp)
    _, best_c1, clf_l1, vp_l1 = best_l1
    up_l1 = clf_l1.predict_proba(Un)
    nz_l1 = int(np.sum(np.any(np.abs(clf_l1.coef_) > 1e-4, axis=0)))
    np_l1 = int(np.sum(np.abs(clf_l1.coef_) > 1e-4)) + 3
    models_out.append((f"M1_SparseL1_Linear(C={best_c1})", nz_l1, np_l1, vp_l1, up_l1))

    # 2) Ridge L2 Linear (all 38 pure 7-TF spot features)
    best_l2 = None
    for C in [0.0005, 0.003, 0.02, 0.1]:
        clf = LogisticRegression(C=C, solver="lbfgs", max_iter=300, random_state=42)
        clf.fit(Xn, ty)
        vp = clf.predict_proba(Vn)
        vll = float(-np.log(np.maximum(vp[np.arange(len(vy)), vy], 1e-12)).mean())
        if best_l2 is None or vll < best_l2[0]:
            best_l2 = (vll, C, clf, vp)
    _, best_c2, clf_l2, vp_l2 = best_l2
    up_l2 = clf_l2.predict_proba(Un)
    models_out.append((f"M2_RidgeL2_Linear(C={best_c2})", F, 3 * F + 3, vp_l2, up_l2))

    # 3) Tiny Bottleneck MLP (38 -> 16 -> 3)
    vp_b, up_b, np_b = fit_mlp(Xn, ty, Vn, vy, Un, uy, h1=16, h2=None, wd=0.10, dropout=0.25, epochs=30)
    models_out.append(("M3_TinyBottleneck_MLP16", F, np_b, vp_b, up_b))

    # 4) Deep v3-style MLP (38 -> 128 -> 64 -> 3)
    vp_d, up_d, np_d = fit_mlp(Xn, ty, Vn, vy, Un, uy, h1=128, h2=64, wd=0.06, dropout=0.30, epochs=30)
    models_out.append(("M4_Deep_128x64_MLP", F, np_d, vp_d, up_d))

    hdr = f"{'Model':<30} {'Feats':>5} {'Params':>6} | {'Val dLL':>8} {'Uns dLL':>8} | {'Calls':>6} {'WR%':>6} {'NetR':>8} {'PF':>5} {'MaxDD':>6} | {'Mo+':>5} {'Wk+':>6} {'Day+':>7} {'Sym+':>5}"
    print(hdr)
    print("-" * len(hdr))
    for name, nf, npar, vp, up in models_out:
        vll = float(-np.log(np.maximum(vp[np.arange(len(vy)), vy], 1e-12)).mean())
        ull = float(-np.log(np.maximum(up[np.arange(len(uy)), uy], 1e-12)).mean())
        # Tune probability threshold on VAL (strictly honest), evaluate ONCE on UNSEEN
        best_thr = (0.45, 0.08)
        best_val_score = -1e9
        for pt, gt in [(0.38, 0.04), (0.40, 0.05), (0.42, 0.06), (0.45, 0.08), (0.48, 0.10)]:
            part = np.sort(vp, axis=1)
            pred = vp.argmax(axis=1)
            call = (part[:, -1] >= pt) & ((part[:, -1] - part[:, -2]) >= gt) & (pred != 2)
            st = sim_signals(pred, call, vts, vsym, vlr, vsr, cooldown)
            if st["calls"] >= 80:
                score = st["net_r"] / max(st["max_dd"], 5.0)
                if score > best_val_score:
                    best_val_score = score
                    best_thr = (pt, gt)
        pt, gt = best_thr
        part = np.sort(up, axis=1)
        pred = up.argmax(axis=1)
        call = (part[:, -1] >= pt) & ((part[:, -1] - part[:, -2]) >= gt) & (pred != 2)
        st = sim_signals(pred, call, uts, usym, ulr, usr, cooldown)
        print(
            f"{name:<30} {nf:>5} {npar:>6} | {vbase-vll:>+8.5f} {ubase-ull:>+8.5f} | "
            f"{st['calls']:>6} {st['wr']*100:>5.1f}% {st['net_r']:>+8.1f} {st['pf']:>5.2f} {st['max_dd']:>6.1f} | "
            f"{st['months_pos'][0]}/{st['months_pos'][1]:<3} {st['weeks_pos'][0]:>2}/{st['weeks_pos'][1]:<3} "
            f"{st['days_pos'][0]:>3}/{st['days_pos'][1]:<3} {st['syms_pos'][0]:>2}/{st['syms_pos'][1]:<2}"
        )
        if st["calls"] > 0:
            print(f"    -> Val-chosen gate p>={pt:.2f}, gap>={gt:.2f} | By asset class: {st['by_class']}")

    # Print top cross-TF features discovered by Sparse L1 (buy/sell directional weights)
    W = clf_l1.coef_
    dir_w = W[0] - W[1]  # positive = bullish edge, negative = bearish edge
    imp = np.max(np.abs(W), axis=0)
    top = np.argsort(imp)[::-1][:14]
    print("\n=== TOP DISCOVERED MULTI-TIMEFRAME SPOT SIGNALS (Sparse L1 Linear) ===")
    for i in top:
        if imp[i] <= 1e-4:
            continue
        print(f"  {FEATURE_NAMES[i]:<16} max|w|={imp[i]:.4f}  (Buy-Sell slope={dir_w[i]:+.4f}  Flat_w={W[2, i]:+.4f})")

    # ---- PART 2: EXPLICIT HUMAN-READABLE MULTI-TIMEFRAME STRATEGY DISCOVERY ----
    print("\n=== PART 2: AUTOMATICALLY DISCOVERED MULTI-TIMEFRAME SPOT RULES (Validated on 2026-04..07 -> Tested ONCE on UNSEEN 2026-08..11) ===")
    # Train shallow directional trees for Long expectancy (tlr > 0) and Short expectancy (tsr > 0)
    discovered = []
    for side, side_name, tr_r, va_r, un_r, pred_code in [
        ("LONG", "LONG", tlr, vlr, ulr, 0),
        ("SHORT", "SHORT", tsr, vsr, usr, 1),
    ]:
        y_bin = (tr_r > 0.0).astype(np.int32)
        for depth in (2, 3):
            tree = DecisionTreeClassifier(
                max_depth=depth,
                min_samples_leaf=max(1200, len(tx) // 120),
                class_weight="balanced",
                random_state=42,
            )
            tree.fit(tx, y_bin)
            rules = extract_tree_rules(tree, FEATURE_NAMES)
            v_leaf = tree.apply(vx)
            u_leaf = tree.apply(ux)
            for leaf_id, cond_str, _ in rules:
                vm = (v_leaf == leaf_id)
                vst = sim_signals(np.full(len(vy), pred_code), vm, vts, vsym, vlr, vsr, cooldown)
                # Strict validation filter: must be genuinely profitable across multiple assets on unseen VAL months
                if vst["calls"] >= 60 and vst["pf"] >= 1.06 and vst["syms_pos"][0] >= max(3, vst["syms_pos"][1] // 2):
                    um = (u_leaf == leaf_id)
                    ust = sim_signals(np.full(len(uy), pred_code), um, uts, usym, ulr, usr, cooldown)
                    discovered.append((vst["pf"], side_name, depth, cond_str, vst, ust))

    discovered.sort(key=lambda x: x[0], reverse=True)
    seen_conds = set()
    shown = 0
    for _vpf, side_name, depth, cond_str, vst, ust in discovered:
        if cond_str in seen_conds:
            continue
        seen_conds.add(cond_str)
        shown += 1
        print(f"\n  Strategy #{shown} [{side_name}, depth={depth}]:")
        print(f"    RULE:   IF {cond_str}")
        print(f"    VAL     (4 unseen mo): {vst['calls']:>4}t | WR={vst['wr']*100:.1f}% | NetR={vst['net_r']:>+6.1f}R | PF={vst['pf']:.2f} | MaxDD={vst['max_dd']:.1f}R | Syms+={vst['syms_pos'][0]}/{vst['syms_pos'][1]}")
        print(f"    UNSEEN  (4 unseen mo): {ust['calls']:>4}t | WR={ust['wr']*100:.1f}% | NetR={ust['net_r']:>+6.1f}R | PF={ust['pf']:.2f} | MaxDD={ust['max_dd']:.1f}R | Mo+={ust['months_pos'][0]}/{ust['months_pos'][1]} | Wk+={ust['weeks_pos'][0]}/{ust['weeks_pos'][1]} | Day+={ust['days_pos'][0]}/{ust['days_pos'][1]} | Syms+={ust['syms_pos'][0]}/{ust['syms_pos'][1]}")
        print(f"    ASSETS  (UNSEEN):      {ust['by_class']}")
        if shown >= 8:
            break
    if shown == 0:
        print("  No shallow single-leaf rule cleared the strict multi-asset PF >= 1.06 validation bar on this horizon.")


if __name__ == "__main__":
    main()
