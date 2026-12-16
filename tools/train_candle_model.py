#!/usr/bin/env python3
"""Head-to-head benchmark: Pure Raw-Candle Sequence Model (zero indicators) vs
24-Feature Indicator Model on multi-year history + strictly unseen 2026 candles.

Pure Raw-Candle features (NO EMA, NO RSI, NO VWAP, NO ATR):
  - Last W=16 closed candles, normalized solely by the window's own median bar range `s`.
  - Per candle k in 0..16:
      [ (O_k - C_now)/s, (H_k - C_now)/s, (L_k - C_now)/s, (C_k - C_now)/s,
        (C_k - O_k)/range_k, log1p(range_k / s) ] -> 96 raw candle features.
  - Model: 96 -> 128 (ReLU + Dropout) -> 64 (ReLU + Dropout) -> 3 (Buy/Sell/Flat)
    trained with Triple-Barrier TP-before-SL labels (conservative SL-first after spread).

Strict 3-way chronological split:
  - Train (60%) / Val (20% for early stopping) / STRICTLY UNSEEN Test (final 20% + Dec 2026 live).
"""

from __future__ import annotations

import json
import math
import os
import sys
from pathlib import Path
import numpy as np

ROOT = Path(__file__).resolve().parent.parent
BENCH_DIR = Path(os.environ.get("TALYON_BENCH_DIR", str(ROOT / "data")))
sys.path.insert(0, str(ROOT / "tools"))
import train_gpu as ind_mod

W = 16
RAW_F = W * 6  # 96 pure candle values


def load_bars(path: Path, default_spread: float = 0.22):
    rows = []
    with path.open("r", encoding="utf-8", errors="replace") as f:
        hdr = f.readline().strip().lower().split(",")
        has_ts = "timestamp" in hdr
        ti = hdr.index("timestamp") if has_ts else 0
        oi = hdr.index("open") if "open" in hdr else 1
        hi = hdr.index("high") if "high" in hdr else 2
        li = hdr.index("low") if "low" in hdr else 3
        ci = hdr.index("close") if "close" in hdr else 4
        vi = hdr.index("tick_volume") if "tick_volume" in hdr else (5 if len(hdr) > 5 else -1)
        si = hdr.index("spread_price") if "spread_price" in hdr else -1
        for line in f:
            p = line.strip().split(",")
            if len(p) < 5: continue
            try:
                t = int(float(p[ti]))
                o, h, l, c = float(p[oi]), float(p[hi]), float(p[li]), float(p[ci])
                v = float(p[vi]) if (vi >= 0 and vi < len(p) and p[vi]) else 1.0
                sp = float(p[si]) if (si >= 0 and si < len(p) and p[si]) else default_spread
            except ValueError:
                continue
            if min(o, h, l, c) <= 0 or h < l: continue
            rows.append((t, o, h, l, c, max(v, 1.0), max(sp, 0.0)))
    rows.sort(key=lambda r: r[0])
    return rows


def raw_candle_features_and_labels(bars: list[tuple], horizon: int, sl_mult: float, tp_mult: float, extra_cost: float = 0.0):
    """Pure raw candle geometry (zero indicators) + exact same Triple-Barrier TP/SL labels."""
    n = len(bars)
    if n <= W + horizon + 25:
        e = np.empty(0, np.float64)
        return np.empty((0, RAW_F), np.float32), np.empty(0, np.int32), e, e, np.empty(0, np.int64)

    ts = np.array([b[0] for b in bars], dtype=np.int64)
    o = np.array([b[1] for b in bars], dtype=np.float64)
    h = np.array([b[2] for b in bars], dtype=np.float64)
    l = np.array([b[3] for b in bars], dtype=np.float64)
    c = np.array([b[4] for b in bars], dtype=np.float64)
    sp = np.array([b[6] + extra_cost for b in bars], dtype=np.float64)
    rng = np.maximum(h - l, 1e-9)
    body = (c - o) / rng

    # Compute window-only median bar range (purely from the 16 raw candles — no ATR indicator!)
    idx = np.arange(W + 5, n - horizon)
    m = len(idx)
    # Vectorized sliding window [m, W]
    offsets = np.arange(-W + 1, 1)  # [-15, ..., 0]
    win = idx[:, None] + offsets[None, :]  # (m, W)

    o_w = o[win]; h_w = h[win]; l_w = l[win]; c_w = c[win]
    r_w = rng[win]; b_w = body[win]
    scale = np.maximum(np.median(r_w, axis=1), 1e-6)  # (m,)
    c_now = c[idx][:, None]
    s_col = scale[:, None]

    # 6 pure candle geometry features per candle, clipped to [-12, 12] to guard extreme news spikes
    f_o = np.clip((o_w - c_now) / s_col, -12.0, 12.0)
    f_h = np.clip((h_w - c_now) / s_col, -12.0, 12.0)
    f_l = np.clip((l_w - c_now) / s_col, -12.0, 12.0)
    f_c = np.clip((c_w - c_now) / s_col, -12.0, 12.0)
    f_b = b_w
    f_r = np.clip(np.log1p(r_w / s_col), 0.0, 4.0)

    X = np.stack([f_o, f_h, f_l, f_c, f_b, f_r], axis=2).reshape(m, RAW_F).astype(np.float32)

    # Exact Triple-Barrier simulation using window median range as risk unit (same scale as ATR)
    risk = sl_mult * scale
    tp_dist = tp_mult * scale
    cost_r = sp[idx] / risk
    entry = c[idx]
    long_r = np.full(m, np.nan, dtype=np.float64)
    short_r = np.full(m, np.nan, dtype=np.float64)
    long_win = np.zeros(m, dtype=bool)
    short_win = np.zeros(m, dtype=bool)
    tp_r = tp_mult / sl_mult

    for step in range(1, horizon + 1):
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

    end_c = c[idx + horizon]
    sl_rem = np.isnan(long_r)
    long_r[sl_rem] = (end_c[sl_rem] - entry[sl_rem]) / risk[sl_rem] - cost_r[sl_rem]
    ss_rem = np.isnan(short_r)
    short_r[ss_rem] = (entry[ss_rem] - end_c[ss_rem]) / risk[ss_rem] - cost_r[ss_rem]

    buy_ok = (long_win | (long_r > 0.55)) & (~short_win)
    sell_ok = (short_win | (short_r > 0.55)) & (~long_win)
    Y = np.where(buy_ok & ~sell_ok, 0, np.where(sell_ok & ~buy_ok, 1, 2)).astype(np.int32)
    return X, Y, long_r, short_r, ts[idx]


def train_and_eval_3way(tx, ty, vx, vy, vlr, vsr, ux, uy, ulr, usr, label: str, h1=128, h2=64, epochs=50, wd=0.05, dropout=0.30, step_bars=12):
    """Train on Train, early-stop on Val, evaluate ONCE on strictly UNSEEN Test."""
    feat_n = tx.shape[1]
    mean = tx.mean(axis=0).astype(np.float64)
    std = np.maximum(tx.std(axis=0).astype(np.float64), 1e-3)
    Xn = ((tx - mean) / std).astype(np.float32)
    Vn = ((vx - mean) / std).astype(np.float32)
    Un = ((ux - mean) / std).astype(np.float32)

    counts = np.bincount(ty, minlength=3).astype(np.float64) / len(ty)
    val_base = float(-np.log(np.maximum(counts[vy], 1e-12)).mean())
    unseen_base = float(-np.log(np.maximum(counts[uy], 1e-12)).mean())

    rng = np.random.default_rng(42)
    W1 = rng.normal(0.0, math.sqrt(2.0 / feat_n), size=(h1, feat_n)).astype(np.float32)
    b1 = np.zeros(h1, dtype=np.float32)
    W2 = rng.normal(0.0, math.sqrt(2.0 / h1), size=(h2, h1)).astype(np.float32)
    b2 = np.zeros(h2, dtype=np.float32)
    W3 = rng.normal(0.0, math.sqrt(2.0 / h2), size=(3, h2)).astype(np.float32)
    b3 = np.zeros(3, dtype=np.float32)
    params = [W1, b1, W2, b2, W3, b3]
    ms = [np.zeros_like(p) for p in params]
    vs = [np.zeros_like(p) for p in params]
    step = 0
    lr0 = 1.2e-3
    batch = 1024
    best_vll = 1e9
    best_params = None
    stale = 0
    keep = 1.0 - dropout

    for ep in range(1, epochs + 1):
        lr = lr0 * (ep / 3.0) if ep <= 3 else lr0 * (0.05 + 0.95 * 0.5 * (1.0 + math.cos(math.pi * (ep - 3) / max(epochs - 3, 1))))
        order = rng.permutation(len(Xn))
        for s in range(0, len(order), batch):
            idx = order[s:s + batch]
            xb, yb = Xn[idx], ty[idx]
            bs = len(idx)
            z1 = xb @ params[0].T + params[1]
            a1 = np.maximum(0.0, z1)
            m1 = (rng.random(a1.shape, dtype=np.float32) < keep).astype(np.float32) / keep
            a1 *= m1
            z2 = a1 @ params[2].T + params[3]
            a2 = np.maximum(0.0, z2)
            m2 = (rng.random(a2.shape, dtype=np.float32) < keep).astype(np.float32) / keep
            a2 *= m2
            logits = a2 @ params[4].T + params[5]
            logits -= logits.max(axis=1, keepdims=True)
            p = np.exp(logits); p /= p.sum(axis=1, keepdims=True)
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
            for pi in range(6):
                ms[pi] = 0.9 * ms[pi] + 0.1 * grads[pi]
                vs[pi] = 0.999 * vs[pi] + 0.001 * (grads[pi] * grads[pi])
                upd = lr * (ms[pi] / bc1) / (np.sqrt(vs[pi] / bc2) + 1e-8)
                if pi in (0, 2, 4):
                    params[pi] *= (1.0 - lr * wd)
                params[pi] -= upd

        vll, vacc, vc45, vc50 = eval_split(params, Vn, vy, vlr, vsr, step_bars)
        if vll < best_vll - 1e-5:
            best_vll = vll
            best_params = [p.copy() for p in params]
            stale = 0
        else:
            stale += 1
            if stale >= 10 and ep >= 15:
                break

    ull, uacc, uc45, uc50 = eval_split(best_params, Un, uy, ulr, usr, step_bars)
    vll, vacc, vc45, vc50 = eval_split(best_params, Vn, vy, vlr, vsr, step_bars)
    print(f"  [{label}]")
    print(f"    VAL    (N={len(vy):>6}): ll={vll:.4f} vs base={val_base:.4f} (d={val_base-vll:+.4f}) | p>=.45: {vc45[0]:>4}t WR={vc45[1]*100:.1f}% {vc45[2]:>+6.1f}R PF={vc45[3]:.2f} | p>=.50: {vc50[0]:>4}t {vc50[2]:>+6.1f}R PF={vc50[3]:.2f}")
    print(f"    UNSEEN (N={len(uy):>6}): ll={ull:.4f} vs base={unseen_base:.4f} (d={unseen_base-ull:+.4f}) | p>=.45: {uc45[0]:>4}t WR={uc45[1]*100:.1f}% {uc45[2]:>+6.1f}R PF={uc45[3]:.2f} | p>=.50: {uc50[0]:>4}t {uc50[2]:>+6.1f}R PF={uc50[3]:.2f}", flush=True)
    return dict(params=best_params, mean=mean, std=std, val_d=val_base - vll, unseen_d=unseen_base - ull, ull=ull, ubase=unseen_base, uc45=uc45, uc50=uc50)


def eval_split(params, X, Y, lr_, sr_, step_bars):
    W1, b1, W2, b2, W3, b3 = params
    a1 = np.maximum(0.0, X @ W1.T + b1)
    a2 = np.maximum(0.0, a1 @ W2.T + b2)
    z = a2 @ W3.T + b3
    z -= z.max(axis=1, keepdims=True)
    P = np.exp(z); P /= P.sum(axis=1, keepdims=True)
    ll = float(-np.log(np.maximum(P[np.arange(len(Y)), Y], 1e-12)).mean())
    acc = float((P.argmax(axis=1) == Y).mean())

    def sim(p_thr, gap_thr):
        part = np.sort(P, axis=1)
        top, sec = part[:, -1], part[:, -2]
        pred = P.argmax(axis=1)
        called = (top >= p_thr) & ((top - sec) >= gap_thr) & (pred != 2)
        calls = wins = 0; gw = gl = 0.0; i = 0; n = len(Y)
        while i < n:
            if called[i]:
                r = float(lr_[i] if pred[i] == 0 else sr_[i])
                calls += 1
                if r > 0: wins += 1; gw += r
                else: gl += -r
                i += step_bars
            else:
                i += 1
        pf = gw / gl if gl > 1e-9 else (9.99 if gw > 0 else 0.0)
        return calls, (wins / calls if calls else 0.0), gw - gl, pf

    return ll, acc, sim(0.45, 0.08), sim(0.50, 0.10)


def main():
    print("=================================================================")
    print("BENCHMARK 1: MULTI-MARKET SWING (11 H1 + 5 D1, STRICT 60/20/20)")
    print("=================================================================", flush=True)
    raw_groups, ind_groups = [], []
    for name in ind_mod.PROMOTED_H1:
        p = ROOT / "data" / "bars" / f"{name}_h1_broker_time.csv"
        if not p.exists(): continue
        bars = ind_mod.read_csv_bars(p)
        rg = raw_candle_features_and_labels(bars, horizon=16, sl_mult=1.5, tp_mult=2.0)
        ig = ind_mod.compute_features_and_triple_barrier(bars, horizon=16, sl_atr=1.5, tp_atr=2.0)
        raw_groups.append(rg)
        ind_groups.append(ig)
    for name in ind_mod.PROMOTED_D1:
        p = ROOT / "data" / "bars" / f"{name}_d1_broker_time.csv"
        if not p.exists(): continue
        bars = ind_mod.read_csv_bars(p)
        raw_groups.append(raw_candle_features_and_labels(bars, horizon=12, sl_mult=1.5, tp_mult=2.0))
        ind_groups.append(ind_mod.compute_features_and_triple_barrier(bars, horizon=12, sl_atr=1.5, tp_atr=2.0))

    def split60_20_20(groups):
        tr, va, un = ([], [], [], []), ([], [], [], []), ([], [], [], [])
        for g in groups:
            X, Y, lr_, sr_ = g[0], g[1], g[2], g[3]
            n = len(X)
            if n < 200: continue
            c1, c2 = int(n * 0.60), int(n * 0.80)
            for dst, a, b in [(tr, 0, c1), (va, c1, c2), (un, c2, n)]:
                dst[0].append(X[a:b]); dst[1].append(Y[a:b]); dst[2].append(lr_[a:b]); dst[3].append(sr_[a:b])
        return tuple(np.concatenate(x) for x in tr), tuple(np.concatenate(x) for x in va), tuple(np.concatenate(x) for x in un)

    (r_tx, r_ty, _, _), (r_vx, r_vy, r_vlr, r_vsr), (r_ux, r_uy, r_ulr, r_usr) = split60_20_20(raw_groups)
    (i_tx, i_ty, _, _), (i_vx, i_vy, i_vlr, i_vsr), (i_ux, i_uy, i_ulr, i_usr) = split60_20_20(ind_groups)
    print(f"Swing pool: train={len(r_tx)}, val={len(r_vx)}, STRICTLY_UNSEEN={len(r_ux)}", flush=True)
    res_raw_sw = train_and_eval_3way(r_tx, r_ty, r_vx, r_vy, r_vlr, r_vsr, r_ux, r_uy, r_ulr, r_usr, "SWING PURE RAW CANDLES (96 inputs, ZERO indicators)", wd=0.06, dropout=0.30)
    res_ind_sw = train_and_eval_3way(i_tx, i_ty, i_vx, i_vy, i_vlr, i_vsr, i_ux, i_uy, i_ulr, i_usr, "SWING 24-FEATURE INDICATORS (v3)", wd=0.04, dropout=0.25)

    # 9-YEAR XAUUSD M5 + STRICTLY UNSEEN 2026 + LIVE DEC 2026
    m5_9y = BENCH_DIR / "xauusd_m5_2018_2026.csv"
    m5_dec = BENCH_DIR / "xauusd_m5_unseen_dec2026.csv"
    if m5_9y.exists():
        print("\n=================================================================")
        print("BENCHMARK 2: 9-YEAR XAUUSD M5 (Train 2018-2024 | Val 2025 | UNSEEN 2026 + DEC 2026)")
        print("=================================================================", flush=True)
        bars_9y = load_bars(m5_9y, default_spread=0.22)
        bars_dec = load_bars(m5_dec, default_spread=0.22) if m5_dec.exists() else []
        print(f"Loaded 9y XAUUSD M5: {len(bars_9y)} bars | Live unseen Oct-Dec 2026 GC=F: {len(bars_dec)} bars", flush=True)

        # Pure raw candles
        rX, rY, rLR, rSR, rTS = raw_candle_features_and_labels(bars_9y, horizon=16, sl_mult=1.8, tp_mult=2.7, extra_cost=0.07)
        t_2025 = 1735689600  # 2025-01-01 UTC
        t_2026 = 1767225600  # 2026-01-01 UTC
        m_tr = rTS < t_2025
        m_va = (rTS >= t_2025) & (rTS < t_2026)
        m_un = rTS >= t_2026
        print(f"9y Raw M5 split: train(2018-24)={m_tr.sum()}, val(2025)={m_va.sum()}, UNSEEN(2026)={m_un.sum()}", flush=True)
        res_raw_m5 = train_and_eval_3way(
            rX[m_tr], rY[m_tr], rX[m_va], rY[m_va], rLR[m_va], rSR[m_va],
            rX[m_un], rY[m_un], rLR[m_un], rSR[m_un],
            "XAUUSD M5 9-YEAR PURE RAW CANDLES (96 inputs, ZERO indicators)", wd=0.08, dropout=0.35, epochs=40
        )

        # 24-feature indicators on exact same 9-year split
        iX, iY, iLR, iSR, _ = ind_mod.compute_features_and_triple_barrier(bars_9y, horizon=16, sl_atr=1.8, tp_atr=2.7, extra_cost=0.07)
        # Align timestamps for indicator split (21..n-16)
        ts_all = np.array([b[0] for b in bars_9y], dtype=np.int64)
        # Recompute mask cleanly using same chronological proportions if len differs slightly
        n_i = len(iX)
        c_tr = int(n_i * (m_tr.sum() / len(rX)))
        c_va = int(n_i * ((m_tr.sum() + m_va.sum()) / len(rX)))
        res_ind_m5 = train_and_eval_3way(
            iX[:c_tr], iY[:c_tr], iX[c_tr:c_va], iY[c_tr:c_va], iLR[c_tr:c_va], iSR[c_tr:c_va],
            iX[c_va:], iY[c_va:], iLR[c_va:], iSR[c_va:],
            "XAUUSD M5 9-YEAR 24-FEATURE INDICATORS (v3)", wd=0.08, dropout=0.35, epochs=40
        )

        # Also test BOTH trained models on the 100% live Yahoo Oct-Dec 15 2026 unseen candles!
        if bars_dec:
            dX, dY, dLR, dSR, _ = raw_candle_features_and_labels(bars_dec, horizon=16, sl_mult=1.8, tp_mult=2.7, extra_cost=0.07)
            dXn = ((dX - res_raw_m5["mean"]) / res_raw_m5["std"]).astype(np.float32)
            dll, _, dc45, dc50 = eval_split(res_raw_m5["params"], dXn, dY, dLR, dSR, 12)
            cnt_r = np.bincount(rY[m_tr], minlength=3) / m_tr.sum()
            dbase = float(-np.log(np.maximum(cnt_r[dY], 1e-12)).mean())
            print(f"    LIVE DEC-2026 UNSEEN (Raw Candles): ll={dll:.4f} vs base={dbase:.4f} (d={dbase-dll:+.4f}) | p>=.45: {dc45[0]}t {dc45[2]:+.1f}R PF={dc45[3]:.2f}")

            diX, diY, diLR, diSR, _ = ind_mod.compute_features_and_triple_barrier(bars_dec, horizon=16, sl_atr=1.8, tp_atr=2.7, extra_cost=0.07)
            diXn = ((diX - res_ind_m5["mean"]) / res_ind_m5["std"]).astype(np.float32)
            dill, _, dic45, dic50 = eval_split(res_ind_m5["params"], diXn, diY, diLR, diSR, 12)
            cnt_i = np.bincount(iY[:c_tr], minlength=3) / c_tr
            dibase = float(-np.log(np.maximum(cnt_i[diY], 1e-12)).mean())
            print(f"    LIVE DEC-2026 UNSEEN (24-Feat Ind): ll={dill:.4f} vs base={dibase:.4f} (d={dibase-dill:+.4f}) | p>=.45: {dic45[0]}t {dic45[2]:+.1f}R PF={dic45[3]:.2f}")


if __name__ == "__main__":
    main()
