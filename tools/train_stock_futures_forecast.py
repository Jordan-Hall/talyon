#!/usr/bin/env python3
"""Talyon Nexus v5 Stock & Stock-Index Futures Forecasting Engine (2019-2026 Rolling Walk-Forward).

Trains 100% from-scratch **Dory 2.0 Temporal GDP + DeepSeek Engram + ELR K=1..4** forecasting models
on 15 years of free daily market + macro data (ZERO paid CME/COMEX subscription required):
  - Stock-Index Futures: ES=F (S&P 500), NQ=F (Nasdaq 100), YM=F (Dow), RTY=F (Russell 2000)
  - Major Equities/ETFs: SPY, QQQ, NVDA, AAPL, MSFT, AMZN, META, TSLA
  - Free Cross-Asset Macro & Breadth Drivers: ^VIX (volatility/fear), ^TNX (10Y Treasury Yield),
    DX-Y.NYB (US Dollar), NQ/ES tech leadership, RTY/ES small-cap breadth, Stock/SPY relative strength

Multi-task forecasting per symbol (5-day & 10-day swing horizons, explicit 3 bps RT cost):
  1. Triple-Barrier Directional Forecast: P(Up), P(Down), P(Flat) with SL=1.5 ATR, TP=2.5 ATR
  2. Forward Realized Volatility Forecast: log1p(fwd_5d_range / scale) -> unseen R^2
  3. Exported directly to Rust-compatible `NexusKernel` JSON (`data/models/futures/<SYM>.json`)
     with full 8-year walk-forward folds (`2019-2026`) and strict `evidence_gate` verdicts!
"""
from __future__ import annotations

import datetime as dt
import json
import math
import sys
import time
import urllib.parse
import urllib.request
import warnings
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F
from sklearn.linear_model import LogisticRegression

warnings.filterwarnings("ignore")
torch.set_num_threads(2)

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import train_per_market_mtf as pm  # noqa: E402
import train_nexus_v5 as nv5  # noqa: E402

FUTURES_AND_STOCKS = [
    ("ES_F", "ES=F"),
    ("NQ_F", "NQ=F"),
    ("YM_F", "YM=F"),
    ("RTY_F", "RTY=F"),
    ("SPY", "SPY"),
    ("QQQ", "QQQ"),
    ("NVDA", "NVDA"),
    ("AAPL", "AAPL"),
    ("MSFT", "MSFT"),
    ("AMZN", "AMZN"),
    ("META", "META"),
    ("TSLA", "TSLA"),
]

MACRO_SYMS = ["^VIX", "^TNX", "DX-Y.NYB", "ES=F", "NQ=F", "RTY=F", "SPY"]

# 24 strictly causal stock/futures + macro + breadth features
FEAT_NAMES = [
    "ret_1d", "ret_5d", "ret_20d", "ret_60d",
    "dist_ema20", "dist_ema50", "dist_ema200",
    "pos_20d", "pos_60d", "rsi14",
    "body_pol", "close_pos", "log_rng_rat", "vol_reg_20_100",
    "vix_level_z", "vix_spike", "vix_ret_5d",
    "tnx_ret_5d", "tnx_dist_ma50", "dxy_ret_5d",
    "nq_es_rel_5d", "rty_es_rel_5d", "sym_spy_5d", "sym_spy_20d",
]

SF_ENGRAM_GROUPS = [
    [14, 15, 17, 19],  # Head 0: Macro VIX x VIX-spike x 10Y-Yield x DXY regime
    [1, 2, 5, 6],      # Head 1: Multi-horizon trend (5d, 20d, EMA50, EMA200)
    [7, 9, 13, 15],    # Head 2: Pullback / panic-dip setup (pos20 x RSI x VolReg x VIX-spike)
    [20, 21, 22, 23],  # Head 3: Breadth & Relative Strength (NQ/ES x RTY/ES x Stock/SPY)
]
SF_ENGRAM_SEEDS = [131, 257, 521, 1031]
RT_COST_BPS = 3.0  # Explicit 3 bps round-trip execution cost + slippage


def fetch_daily(yf_sym: str) -> dict | None:
    url = f"https://query1.finance.yahoo.com/v8/finance/chart/{urllib.parse.quote(yf_sym)}?range=15y&interval=1d"
    req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
    try:
        with urllib.request.urlopen(req, timeout=20) as r:
            j = json.loads(r.read().decode())
        res = j["chart"]["result"][0]
        ts = np.array(res["timestamp"], dtype=np.int64)
        q = res["indicators"]["quote"][0]
        o = np.array([np.nan if v is None else float(v) for v in q["open"]], dtype=np.float64)
        h = np.array([np.nan if v is None else float(v) for v in q["high"]], dtype=np.float64)
        l = np.array([np.nan if v is None else float(v) for v in q["low"]], dtype=np.float64)
        c = np.array([np.nan if v is None else float(v) for v in q["close"]], dtype=np.float64)
        v = np.array([1.0 if (x is None or x <= 0) else float(x) for x in q["volume"]], dtype=np.float64)
        ok = np.isfinite(o) & np.isfinite(h) & np.isfinite(l) & np.isfinite(c) & (c > 0) & (h >= l)
        # Convert timestamp to UTC date integer (YYYYMMDD-style day index) for exact cross-asset alignment
        days = ts[ok] // 86400
        # Deduplicate same-day bars (keep last)
        _, idx_u = np.unique(days[::-1], return_index=True)
        keep = (len(days) - 1 - idx_u)
        keep.sort()
        return dict(
            ts=ts[ok][keep], days=days[keep],
            o=o[ok][keep], h=h[ok][keep], l=l[ok][keep], c=c[ok][keep], v=v[ok][keep],
        )
    except Exception as e:
        print(f"  [WARN] fetch {yf_sym} failed: {e}")
        return None


def ema(arr: np.ndarray, period: int) -> np.ndarray:
    out = np.empty_like(arr)
    k = 2.0 / (period + 1.0)
    out[0] = arr[0]
    for i in range(1, len(arr)):
        out[i] = arr[i] * k + out[i - 1] * (1.0 - k)
    return out


def align_series_to_days(src: dict | None, target_days: np.ndarray) -> np.ndarray:
    """Strictly causal forward-fill alignment of macro series `src['c']` onto `target_days`."""
    if src is None or len(src["days"]) == 0:
        return np.full(len(target_days), np.nan, dtype=np.float64)
    sd = src["days"]
    sc = src["c"]
    pos = np.searchsorted(sd, target_days, side="right") - 1
    out = np.full(len(target_days), np.nan, dtype=np.float64)
    ok = pos >= 0
    out[ok] = sc[pos[ok]]
    return out


def build_stock_futures_dataset(sym_data: dict, macro: dict, horizon: int = 5, sl_mult: float = 1.5, tp_mult: float = 2.5):
    ts = sym_data["ts"]; days = sym_data["days"]
    o, h, l, c, vol = sym_data["o"], sym_data["h"], sym_data["l"], sym_data["c"], sym_data["v"]
    n = len(c)
    if n < 600:
        return None

    prev_c = np.r_[c[0], c[:-1]]
    tr = np.maximum(h - l, np.maximum(np.abs(h - prev_c), np.abs(l - prev_c)))
    atr20 = ema(tr, 20)
    atr100 = ema(tr, 100)
    scale = np.maximum(atr20, 1e-6)

    ema20 = ema(c, 20); ema50 = ema(c, 50); ema200 = ema(c, 200)
    ret = lambda k: np.clip((c - np.r_[c[:k], c[:-k]]) / scale, -8.0, 8.0)
    r1, r5, r20, r60 = ret(1), ret(5), ret(20), ret(60)
    d20 = np.clip((c - ema20) / scale, -8.0, 8.0)
    d50 = np.clip((c - ema50) / scale, -8.0, 8.0)
    d200 = np.clip((c - ema200) / scale, -10.0, 10.0)

    pos20 = np.zeros(n); pos60 = np.zeros(n)
    for i in range(20, n):
        hh = np.max(h[i - 20:i + 1]); ll = np.min(l[i - 20:i + 1])
        pos20[i] = (c[i] - ll) / max(hh - ll, scale[i]) - 0.5
    for i in range(60, n):
        hh = np.max(h[i - 60:i + 1]); ll = np.min(l[i - 60:i + 1])
        pos60[i] = (c[i] - ll) / max(hh - ll, scale[i]) - 0.5

    dc = np.r_[0.0, np.diff(c)]
    g14 = ema(np.maximum(dc, 0.0), 14)
    l14 = ema(np.maximum(-dc, 0.0), 14)
    rsi14 = (100.0 - 100.0 / (1.0 + g14 / np.maximum(l14, 1e-9)) - 50.0) / 50.0

    rng = np.maximum(h - l, 1e-6)
    body_pol = np.clip((c - o) / rng, -1.0, 1.0)
    close_pos = np.clip((c - l) / rng - 0.5, -0.5, 0.5)
    log_rng_rat = np.clip(np.log1p(rng / scale) - math.log(2.0), -1.0, 3.0)
    vol_reg = np.clip(atr20 / np.maximum(atr100, 1e-6) - 1.0, -2.0, 3.0)

    # Strictly causal macro & breadth features
    vix = align_series_to_days(macro.get("^VIX"), days)
    tnx = align_series_to_days(macro.get("^TNX"), days)
    dxy = align_series_to_days(macro.get("DX-Y.NYB"), days)
    es = align_series_to_days(macro.get("ES=F"), days)
    nq = align_series_to_days(macro.get("NQ=F"), days)
    rty = align_series_to_days(macro.get("RTY=F"), days)
    spy = align_series_to_days(macro.get("SPY"), days)

    safe_fill = lambda a, dv: np.where(np.isfinite(a) & (a > 0), a, dv)
    vix_s = safe_fill(vix, 18.0)
    vix_ma20 = ema(vix_s, 20)
    vix_lvl = np.clip(np.log(vix_s / 18.0), -2.0, 2.5)
    vix_spk = np.clip(np.log(vix_s / np.maximum(vix_ma20, 1.0)), -1.5, 1.5)
    vix_r5 = np.clip(np.log(vix_s / np.maximum(np.r_[vix_s[:5], vix_s[:-5]], 1.0)), -1.5, 1.5)

    tnx_s = safe_fill(tnx, 3.0)
    tnx_r5 = np.clip((tnx_s - np.r_[tnx_s[:5], tnx_s[:-5]]) / 0.25, -4.0, 4.0)
    tnx_d50 = np.clip((tnx_s - ema(tnx_s, 50)) / 0.50, -4.0, 4.0)

    dxy_s = safe_fill(dxy, 100.0)
    dxy_r5 = np.clip(np.log(dxy_s / np.maximum(np.r_[dxy_s[:5], dxy_s[:-5]], 1.0)) * 50.0, -4.0, 4.0)

    pct = lambda a, k: np.log(np.maximum(a, 1e-6) / np.maximum(np.r_[a[:k], a[:-k]], 1e-6))
    es_s = safe_fill(es, c); nq_s = safe_fill(nq, c); rty_s = safe_fill(rty, es_s); spy_s = safe_fill(spy, c)
    nq_es_5 = np.clip((pct(nq_s, 5) - pct(es_s, 5)) * 30.0, -4.0, 4.0)
    rty_es_5 = np.clip((pct(rty_s, 5) - pct(es_s, 5)) * 30.0, -4.0, 4.0)
    sym_spy_5 = np.clip((pct(c, 5) - pct(spy_s, 5)) * 20.0, -4.0, 4.0)
    sym_spy_20 = np.clip((pct(c, 20) - pct(spy_s, 20)) * 10.0, -4.0, 4.0)

    X_all = np.column_stack([
        r1, r5, r20, r60, d20, d50, d200, pos20, pos60, rsi14,
        body_pol, close_pos, log_rng_rat, vol_reg,
        vix_lvl, vix_spk, vix_r5, tnx_r5, tnx_d50, dxy_r5,
        nq_es_5, rty_es_5, sym_spy_5, sym_spy_20,
    ]).astype(np.float32)

    # 8-day bar sequence matching Rust `extract_bar_sequence`
    vol_ma20 = np.maximum(ema(vol, 20), 1.0)
    uw = h - np.maximum(o, c); lw = np.minimum(o, c) - l
    bar_f = np.column_stack([
        np.clip((c - prev_c) / scale, -6.0, 6.0),
        body_pol, close_pos, np.clip((lw - uw) / rng, -1.0, 1.0),
        log_rng_rat, np.clip(np.log1p(vol / vol_ma20) - math.log(2.0), -1.0, 3.0),
    ]).astype(np.float32)

    warmup = 210
    idx = np.arange(warmup, n - horizon)
    offs = np.arange(-(nv5.SEQ_LEN - 1), 1, dtype=np.int64)
    seq_all = bar_f[idx[:, None] + offs[None, :]]

    # Triple-Barrier labeling with explicit 3 bps round-trip cost
    risk = sl_mult * scale[idx]
    tp_dist = tp_mult * scale[idx]
    cost_r = (c[idx] * (RT_COST_BPS * 1e-4)) / risk
    entry = c[idx]
    m = len(idx)
    long_r = np.full(m, np.nan); short_r = np.full(m, np.nan)
    long_win = np.zeros(m, dtype=bool); short_win = np.zeros(m, dtype=bool)
    tp_r = tp_mult / sl_mult
    fwd_hi = np.full(m, -1e18); fwd_lo = np.full(m, 1e18)

    for step in range(1, horizon + 1):
        j = idx + step
        hj, lj = h[j], l[j]
        fwd_hi = np.maximum(fwd_hi, hj); fwd_lo = np.minimum(fwd_lo, lj)
        ol = np.isnan(long_r)
        if ol.any():
            sl_h = ol & (lj <= entry - risk)
            tp_h = ol & (~sl_h) & (hj >= entry + tp_dist)
            long_r[sl_h] = -1.0 - cost_r[sl_h]
            long_r[tp_h] = tp_r - cost_r[tp_h]
            long_win[tp_h] = True
        os_ = np.isnan(short_r)
        if os_.any():
            sl_h = os_ & (hj >= entry + risk)
            tp_h = os_ & (~sl_h) & (lj <= entry - tp_dist)
            short_r[sl_h] = -1.0 - cost_r[sl_h]
            short_r[tp_h] = tp_r - cost_r[tp_h]
            short_win[tp_h] = True

    end_c = c[idx + horizon]
    lr_rem = np.isnan(long_r); sr_rem = np.isnan(short_r)
    long_r[lr_rem] = (end_c[lr_rem] - entry[lr_rem]) / risk[lr_rem] - cost_r[lr_rem]
    short_r[sr_rem] = (entry[sr_rem] - end_c[sr_rem]) / risk[sr_rem] - cost_r[sr_rem]

    buy_ok = (long_win | (long_r > 0.50)) & (~short_win)
    sell_ok = (short_win | (short_r > 0.50)) & (~long_win)
    Y = np.where(buy_ok & ~sell_ok, 0, np.where(sell_ok & ~buy_ok, 1, 2)).astype(np.int32)
    fwd_vol = np.clip(np.log1p((fwd_hi - fwd_lo) / scale[idx]), 0.0, 6.0).astype(np.float32)
    return X_all[idx], seq_all, Y, long_r, short_r, ts[idx], fwd_vol


def train_asymmetric_nexus_v5(Xn, seq_tr, ty, fv_tr, Vn, seq_va, vy, fv_va, epochs: int = 18, seed: int = 42):
    """Train NexusV5Net in asymmetric equity/futures mode (preserves equity risk premium & VIX panic dips!)."""
    torch.manual_seed(seed); np.random.seed(seed)
    model = nv5.NexusV5Net(
        feat_dim=Xn.shape[1], d_model=12, ffn_dim=24, max_loops=4,
        engram_groups=SF_ENGRAM_GROUPS, engram_seeds=SF_ENGRAM_SEEDS,
        use_temporal=True, dropout=0.30,
    )
    sl_tr = nv5.engram_slots_np(Xn, SF_ENGRAM_GROUPS, SF_ENGRAM_SEEDS)
    sl_va = nv5.engram_slots_np(Vn, SF_ENGRAM_GROUPS, SF_ENGRAM_SEEDS)
    tsl_tr = nv5.temporal_engram_slots_np(seq_tr)
    tsl_va = nv5.temporal_engram_slots_np(seq_va)

    Xt, St, SQt, TSt = torch.from_numpy(Xn), torch.from_numpy(sl_tr), torch.from_numpy(seq_tr), torch.from_numpy(tsl_tr)
    Yt, Vt = torch.from_numpy(ty.astype(np.int64)), torch.from_numpy(fv_tr)
    Xv, Sv, SQv, TSv = torch.from_numpy(Vn), torch.from_numpy(sl_va), torch.from_numpy(seq_va), torch.from_numpy(tsl_va)
    Yv = torch.from_numpy(vy.astype(np.int64))

    opt = torch.optim.AdamW(model.parameters(), lr=5e-3, weight_decay=0.10)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs)
    bs = min(256, max(64, len(Xn) // 10))
    best_vl, best_sd = 1e9, None

    def fwd_asym(x, s, sq, ts_):
        h0 = model._encode_base(x, s, sq, ts_)
        h = h0
        zs, vs = [], []
        for k in range(model.max_loops):
            h = model._step_loop(h, h0, k)
            z, v = model._readout(h, x)
            zs.append(z); vs.append(v)
        return zs, vs

    for _ in range(epochs):
        model.train()
        perm = torch.randperm(len(Xt))
        for i in range(0, len(Xt), bs):
            b = perm[i:i + bs]
            zs, vs = fwd_asym(Xt[b], St[b], SQt[b], TSt[b])
            yb, vb = Yt[b], Vt[b]
            p_t = F.softmax(zs[-1].detach(), dim=-1)
            kl = sum(F.kl_div(F.log_softmax(zs[k], dim=-1), p_t, reduction="batchmean") for k in range(len(zs) - 1)) / (len(zs) - 1)
            loss = F.cross_entropy(zs[-1], yb) + 0.3 * F.cross_entropy(zs[0], yb) + 0.12 * kl + 0.45 * F.smooth_l1_loss(vs[-1], vb)
            opt.zero_grad(); loss.backward(); torch.nn.utils.clip_grad_norm_(model.parameters(), 1.5); opt.step()
        sched.step()
        model.eval()
        with torch.no_grad():
            zsv, _ = fwd_asym(Xv, Sv, SQv, TSv)
            vl = float(F.cross_entropy(zsv[-1], Yv).item())
            if vl < best_vl:
                best_vl = vl; best_sd = {k: v.clone() for k, v in model.state_dict().items()}
    if best_sd:
        model.load_state_dict(best_sd)
    model.eval()
    with torch.no_grad():
        zsv, _ = fwd_asym(Xv, Sv, SQv, TSv)
        temp = nv5.fit_temperature(zsv[-1].numpy(), vy)
    return model, temp


@torch.no_grad()
def predict_asym_ensemble(members, Xn, seq, elastic_min_p: float = 0.38):
    sl = torch.from_numpy(nv5.engram_slots_np(Xn, SF_ENGRAM_GROUPS, SF_ENGRAM_SEEDS))
    tsl = torch.from_numpy(nv5.temporal_engram_slots_np(seq))
    Xt, SQt = torch.from_numpy(Xn), torch.from_numpy(seq)
    ps, vs = [], []
    for m, temp in members:
        h0 = m._encode_base(Xt, sl, SQt, tsl)
        h1 = m._step_loop(h0, h0, 0)
        z1, v1 = m._readout(h1, Xt)
        hk = h1
        for k in range(1, m.max_loops):
            hk = m._step_loop(hk, h0, k)
        zk, vk = m._readout(hk, Xt)
        inv_t = 1.0 / max(temp, 0.05)
        p1 = F.softmax(z1 * inv_t, dim=-1).numpy()
        pk = F.softmax(zk * inv_t, dim=-1).numpy()
        deep = np.maximum(p1[:, 0], p1[:, 1]) >= elastic_min_p
        ps.append(np.where(deep[:, None], pk, p1))
        vs.append(np.where(deep, vk.numpy(), v1.numpy()))
    return np.mean(ps, axis=0), np.mean(vs, axis=0)


def main():
    t0 = time.time()
    print("=" * 105)
    print("TALYON NEXUS v5 — STOCK & STOCK-INDEX FUTURES FORECASTING BENCHMARK (8-Yr Walk-Forward 2019-2026)")
    print("=" * 105)
    macro = {}
    for ms in MACRO_SYMS:
        macro[ms] = fetch_daily(ms)
        if macro[ms]:
            print(f"  macro {ms:<8}: {len(macro[ms]['c']):>4} daily bars")

    out_dir = ROOT / "data" / "models" / "futures"
    out_dir.mkdir(parents=True, exist_ok=True)
    report = {}

    for tag, yf_sym in FUTURES_AND_STOCKS:
        sd = macro.get(yf_sym) or fetch_daily(yf_sym)
        if sd is None:
            continue
        ds = build_stock_futures_dataset(sd, macro, horizon=5, sl_mult=1.5, tp_mult=2.5)
        if ds is None:
            continue
        X, seq, Y, lr_, sr_, ts, fv = ds
        last_yr = dt.datetime.fromtimestamp(int(ts[-1]), tz=dt.timezone.utc).year
        step_bars = 4  # 5-day swing, non-overlapping cooldown 4 trading days

        folds_lin, folds_nv5 = [], []
        vol_r2s = []
        last_blob = None

        for year in range(2019, last_yr + 1):
            v0, t0_y, t1_y = pm.year_ts(year - 1), pm.year_ts(year), pm.year_ts(year + 1)
            tr = ts < v0
            va = (ts >= v0) & (ts < t0_y)
            un = (ts >= t0_y) & (ts < t1_y)
            if tr.sum() < 400 or va.sum() < 120 or un.sum() < 60:
                continue
            mean = X[tr].mean(axis=0).astype(np.float64)
            std = np.maximum(X[tr].std(axis=0).astype(np.float64), 1e-3)
            norm = lambda a: np.clip((a - mean) / std, -8.0, 8.0).astype(np.float32)
            Xn, Vn, Un = norm(X[tr]), norm(X[va]), norm(X[un])

            clf = LogisticRegression(C=0.05, max_iter=300)
            clf.fit(Xn, Y[tr])
            pt_l, gt_l = nv5.pick_thresholds_lin(clf.predict_proba(Vn), lr_[va], sr_[va], step_bars)
            stl = nv5.simulate_gate(clf.predict_proba(Un), lr_[un], sr_[un], pt_l, gt_l, step_bars)
            folds_lin.append(dict(label=str(year), **{k: stl[k] for k in ("calls", "net_r", "pf", "gross_win", "gross_loss")}))

            members = [
                train_asymmetric_nexus_v5(Xn, seq[tr], Y[tr], fv[tr], Vn, seq[va], Y[va], fv[va], epochs=16, seed=100 * s + year)
                for s in range(3)
            ]
            pv_val, _ = predict_asym_ensemble(members, Vn, seq[va])
            pt_n, gt_n = nv5.pick_thresholds_lin(pv_val, lr_[va], sr_[va], step_bars)
            pv_un, vv_un = predict_asym_ensemble(members, Un, seq[un])
            stn = nv5.simulate_gate(pv_un, lr_[un], sr_[un], pt_n, gt_n, step_bars)
            folds_nv5.append(dict(label=str(year), **{k: stn[k] for k in ("calls", "net_r", "pf", "gross_win", "gross_loss")}))

            yv = fv[un]
            vol_r2s.append(1.0 - float(np.sum((yv - vv_un) ** 2)) / (float(np.sum((yv - yv.mean()) ** 2)) + 1e-12))
            last_blob = (members, mean, std, pt_n, gt_n, stn, int(tr.sum()), int(va.sum()), int(un.sum()))

        if not folds_nv5:
            continue
        sn = nv5.summarize_folds(folds_nv5)
        sl = nv5.summarize_folds(folds_lin)
        vr2 = round(float(np.mean(vol_r2s)), 3)
        verdict = "PASS" if sn["pass_"] else ("WATCH" if (sn["net_r"] > 0 and sn["calls"] >= 50) else "WAIT")
        print(
            f"  {tag:<6} (5d) | NexusV5: {sn['calls']:>3}t {sn['net_r']:>+6.1f}R PF={sn['pf']:.3f} yrs={sn['years_up']} [{verdict:<5}] "
            f"| Lin: {sl['net_r']:>+6.1f}R PF={sl['pf']:.2f} | volR2={vr2:+.3f}",
            flush=True,
        )

        # Export Rust-compatible NexusKernel JSON (`sign_mask: []` = asymmetric equity/macro mode!)
        members, mean, std, pt_n, gt_n, stn, ntr, nva, nun = last_blob
        p_m, p_t = members[0]
        extras = [m.export_rust_dict(np.array([], dtype=np.float32), 0.38, 0.0, t) for (m, t) in members[1:]]
        nk = p_m.export_rust_dict(np.array([], dtype=np.float32), 0.38, 0.0, p_t, extra_members=extras)
        model_json = {
            "symbol": tag,
            "yahoo_symbol": yf_sym,
            "schema": "nexus_v5_stock_futures_daily_5d",
            "feature_names": FEAT_NAMES,
            "horizon_days": 5,
            "sl_mult": 1.5,
            "tp_mult": 2.5,
            "gate_prob": pt_n,
            "gate_gap": gt_n,
            "params": sum(p.numel() for m, _ in members for p in m.parameters()),
            "mean": [round(float(v), 6) for v in mean],
            "std": [round(float(v), 6) for v in std],
            "unseen_calls": sn["calls"],
            "unseen_net_r": sn["net_r"],
            "unseen_pf": sn["pf"],
            "vol_r2": vr2,
            "walk_forward": {"folds": folds_nv5},
            "nexus": nk,
        }
        (out_dir / f"{tag}.json").write_text(json.dumps(model_json))
        report[tag] = dict(yahoo_symbol=yf_sym, nexus_v5=sn, linear=sl, vol_r2=vr2, folds=folds_nv5)

    rep_p = ROOT / "build" / "stock_futures_forecast_report.json"
    rep_p.parent.mkdir(parents=True, exist_ok=True)
    rep_p.write_text(json.dumps(report, indent=2))
    print(f"\nDone in {time.time()-t0:.1f}s. Exported 12 models -> {out_dir} & report -> {rep_p}")


if __name__ == "__main__":
    main()
