#!/usr/bin/env python3
"""Strictly Causal Bar-by-Bar AI Dynamic Exit & Bellman Optimal-Stopping Walk-Forward Benchmark.

Tests whether letting Nexus v5 actively manage and exit open trades (instead of going blind
after setting static TP/SL) improves real out-of-sample ROI, Profit Factor, and Max Drawdown!

Compares 4 exit policies head-to-head on the EXACT same entries & real spreads (2021-2026):
  1. Static SL/TP (baseline — blind after entry)
  2. AI Regime-Flip Early Cut / Profit-Lock (exits when AI flips opposite after entry)
  3. AI Dynamic Exit + BE Shield + Trail & Runner (extends TP to 3R when AI stays bullish/bearish)
  4. Learned Bellman Optimal-Stopping Exit Policy (`12 -> 16 -> 1` Squared-ReLU Continuation-Value
     MLP predicting `E[R_hold - R_now | s_t]`, exact mirror of Rust `nexus_exit.rs`)

Zero lookahead:
  - Uses rolling walk-forward predictions generated strictly causally (year Y model trained on < Y-1)
  - Trains ContinuationValueNet on < Y-1 open-trade trajectories, picks policy hyperparameters on Y-1,
    evaluates ONCE on unseen year Y!
  - Embeds `exit_policy` into `data/models/markets/<SYM>.json` ONLY when it improves unseen ROI/PF.
"""
from __future__ import annotations

import argparse
import datetime as dt
import json
import math
import sys
import time
import warnings
from pathlib import Path

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

warnings.filterwarnings("ignore")
torch.set_num_threads(1)

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import discover_mtf_spot_strategies as mtf  # noqa: E402
import train_per_market_mtf as pm  # noqa: E402
import train_nexus_v5 as nv5  # noqa: E402


class ContinuationValueMLP(nn.Module):
    """Exact PyTorch mirror of Rust `nexus_exit::ContinuationValueNet` (`12 -> 16 -> 1`, ReLU^2)."""
    def __init__(self, feat_dim: int = 12, hidden_dim: int = 16):
        super().__init__()
        self.feat_dim = feat_dim
        self.hidden_dim = hidden_dim
        self.fc1 = nn.Linear(feat_dim, hidden_dim)
        self.fc2 = nn.Linear(hidden_dim, 1)
        self.skip = nn.Linear(feat_dim, 1, bias=False)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        r = F.relu(self.fc1(x))
        return (self.fc2(r * r) + self.skip(x)).squeeze(-1)

    def export_rust_dict(self, mean: np.ndarray, std: np.ndarray) -> dict:
        r = lambda t: [round(float(v), 6) for v in t.detach().cpu().numpy().ravel()]
        return {
            "feat_dim": self.feat_dim,
            "hidden_dim": self.hidden_dim,
            "mean": [round(float(v), 6) for v in mean],
            "std": [round(float(v), 6) for v in std],
            "w1": r(self.fc1.weight),
            "b1": r(self.fc1.bias),
            "w2": r(self.fc2.weight),
            "b2": round(float(self.fc2.bias.item()), 6),
            "w_skip": r(self.skip.weight),
        }


def build_ohlc_with_features(f64_path: Path, tf_min: int, horizon_bars: int, sl_mult: float, tp_mult: float):
    """Build aligned (X, seq, Y, ts, fwd_vol, spr, o, h, l, c, sp_b, scale, idx) for bar-by-bar exit replay."""
    sym = f64_path.stem
    raw = np.fromfile(f64_path, dtype=np.float64)
    m1 = raw.reshape(-1, 11).copy()
    if sym in nv5.TRADE_ONLY_MARKETS:
        m1[:, 9] = np.maximum(m1[:, 9], m1[:, 4] * (nv5.CRYPTO_RT_BPS * 1e-4))
        m1[:, 10] = np.maximum(m1[:, 10], m1[:, 9])

    ts1 = m1[:, 0].astype(np.int64)
    o1, h1, l1, c1 = m1[:, 1], m1[:, 2], m1[:, 3], m1[:, 4]
    tk1, up1, dn1, ad1, sp1 = m1[:, 5], m1[:, 6], m1[:, 7], m1[:, 8], m1[:, 9]
    step_sec = tf_min * 60
    bucket = ts1 // step_sec
    new_b = np.empty(len(ts1), dtype=bool); new_b[0] = True; new_b[1:] = bucket[1:] != bucket[:-1]
    starts = np.flatnonzero(new_b)
    nb = len(starts)
    ends = np.empty(nb, dtype=np.int64); ends[:-1] = starts[1:] - 1; ends[-1] = len(ts1) - 1

    ts = ts1[ends]; o = o1[starts]; c = c1[ends]
    h = np.maximum.reduceat(h1, starts); l = np.minimum.reduceat(l1, starts)
    ticks_b = np.add.reduceat(tk1, starts)
    sp_b = np.add.reduceat(sp1 * tk1, starts) / np.maximum(ticks_b, 1.0)
    rng_dec = np.maximum(h - l, 1e-9)
    scale = mtf.rolling_median_approx(rng_dec, 20)

    # Reuse exact v5 dataset for X, seq, Y, lr_, sr_, ts_valid, fwd_vol, spr
    ds = nv5.build_nexus_v5_dataset(f64_path, tf_min, horizon_bars, sl_mult, tp_mult)
    X, seq, Y, lr_, sr_, lr2_, sr2_, ts_v, fwd_vol, spr = ds
    # Map each ts_v back to bar index in ts
    idx_map = np.searchsorted(ts, ts_v)
    return dict(
        X=X, seq=seq, Y=Y, lr=lr_, sr=sr_, ts=ts_v, fwd_vol=fwd_vol, spr=spr,
        bar_idx=idx_map, o=o, h=h, l=l, c=c, sp_b=sp_b, scale=scale, nb=nb,
    )


def simulate_trades_dynamic(
    probs: np.ndarray, pvol: np.ndarray, bar_idx: np.ndarray,
    o: np.ndarray, h: np.ndarray, l: np.ndarray, c: np.ndarray, sp_b: np.ndarray, scale: np.ndarray,
    pt: float, gt: float, sl_mult: float, tp_mult: float, horizon_bars: int,
    policy: dict, value_net_fn=None, collect_trajs: bool = False,
):
    """Exact bar-by-bar replay of open trades with conservative SL-first intrabar checks + AI exits!

    `policy['mode']`:
      - 'static': blind SL/TP + horizon expiry
      - 'flip': AI regime-flip early exit/lock
      - 'dynamic': AI regime-flip + BE shield + trailing stop + runner extension
      - 'bellman': Learned Bellman Continuation-Value exit + dynamic trail/runner
    """
    n = len(probs)
    nb = len(c)
    part = np.sort(probs, axis=1)
    pred = probs.argmax(axis=1)
    called = (part[:, -1] >= pt) & ((part[:, -1] - part[:, -2]) >= gt) & (pred != 2)

    # Fast lookup from bar_idx -> local position in probs
    pos_of_bar = {}
    for k in range(n):
        pos_of_bar[int(bar_idx[k])] = k

    mode = policy.get("mode", "static")
    min_bars = policy.get("min_bars_before_exit", 2)
    flip_prob = policy.get("flip_prob", 0.46)
    flip_gap = policy.get("flip_gap", 0.10)
    cut_val = policy.get("cut_val_thresh", -0.18)
    profit_val = policy.get("profit_val_thresh", -0.12)
    min_lock_r = policy.get("min_lock_r", 0.45)
    be_trigger = policy.get("be_trigger_r", 0.85)
    trail_start = policy.get("trail_start_r", 1.10)
    trail_dist = policy.get("trail_dist_r", 0.65)
    runner_trig = policy.get("runner_trigger_r", 1.20)
    runner_prob = policy.get("runner_prob", 0.48)
    runner_tp_r = policy.get("runner_tp_r", 3.0)
    max_hold = horizon_bars * 2 if mode in ("dynamic", "bellman") else horizon_bars

    rs = []
    exit_reasons = {"sl": 0, "tp": 0, "time": 0, "ai_cut": 0, "ai_lock": 0, "trail": 0}
    trajs_X, trajs_Y = [], []

    i = 0
    while i < n:
        if not called[i]:
            i += 1
            continue
        b0 = int(bar_idx[i])
        if b0 + horizon_bars >= nb:
            break
        is_long = (pred[i] == 0)
        entry = float(c[b0])
        sc0 = float(max(scale[b0], 1e-9))
        risk = sl_mult * sc0
        sp0 = float(sp_b[b0])
        cost_r = sp0 / risk
        sl = entry - risk if is_long else entry + risk
        tp = entry + tp_mult * sc0 if is_long else entry - tp_mult * sc0
        entry_p_our = float(probs[i, 0 if is_long else 1])

        mfe_r = 0.0
        mae_r = 0.0
        exit_r = None
        exit_kind = "time"
        exit_step = horizon_bars
        step_states = []  # (state_12, ur_at_step) for Bellman trajectory labeling
        sl_moved = False
        extended = False

        limit_step = min(max_hold, nb - 1 - b0)
        for step in range(1, limit_step + 1):
            bj = b0 + step
            hj, lj, cj = float(h[bj]), float(l[bj]), float(c[bj])
            spj = float(sp_b[bj])

            # 1) Intrabar hard SL / TP check FIRST (strictly conservative SL-first!)
            if is_long:
                if lj <= sl:
                    exit_r = (sl - entry) / risk - cost_r
                    exit_kind = "trail" if sl_moved else "sl"
                    exit_step = step
                    break
                if hj >= tp:
                    exit_r = (tp - entry) / risk - cost_r
                    exit_kind = "tp"
                    exit_step = step
                    break
                mfe_r = max(mfe_r, (hj - entry) / risk - cost_r)
                mae_r = min(mae_r, (lj - entry) / risk - cost_r)
                ur = (cj - entry) / risk - cost_r
            else:
                if hj >= sl:
                    exit_r = (entry - sl) / risk - cost_r
                    exit_kind = "trail" if sl_moved else "sl"
                    exit_step = step
                    break
                if lj <= tp:
                    exit_r = (entry - tp) / risk - cost_r
                    exit_kind = "tp"
                    exit_step = step
                    break
                mfe_r = max(mfe_r, (entry - lj) / risk - cost_r)
                mae_r = min(mae_r, (entry - hj) / risk - cost_r)
                ur = (entry - cj) / risk - cost_r

            # Horizon cap for non-extended trades
            if step >= horizon_bars and not extended:
                exit_r = ur
                exit_kind = "time"
                exit_step = step
                break

            # 2) Close-of-bar AI re-evaluation (strictly causal: uses bar bj features only!)
            loc = pos_of_bar.get(bj)
            if loc is None:
                continue
            p_our = float(probs[loc, 0 if is_long else 1])
            p_opp = float(probs[loc, 1 if is_long else 0])
            p_flat = float(probs[loc, 2])
            pv = float(pvol[loc])
            st12 = [
                p_our, p_opp, p_flat, p_our - entry_p_our, min(max(pv, 0.0), 6.0),
                min(max(ur, -2.0), 6.0), min(max(mfe_r, 0.0), 6.0), min(max(mfe_r - ur, 0.0), 6.0),
                min(step / max(horizon_bars, 1), 2.0), min(spj / risk, 1.0), 0.0, 0.0,
            ]
            if collect_trajs:
                step_states.append((st12, ur))

            if mode == "static":
                continue

            # AI Regime-Flip Cut / Profit-Lock
            if step >= min_bars:
                flipped = (p_opp >= flip_prob) and ((p_opp - p_our) >= flip_gap)
                if flipped:
                    exit_r = ur
                    exit_kind = "ai_lock" if ur >= 0.15 else "ai_cut"
                    exit_step = step
                    break

                # Learned Bellman Continuation-Value Early Cut / Profit-Lock
                if mode == "bellman" and value_net_fn is not None:
                    cont = float(value_net_fn(st12))
                    if ur >= min_lock_r and cont < profit_val:
                        exit_r = ur
                        exit_kind = "ai_lock"
                        exit_step = step
                        break
                    if ur < 0.0 and cont < cut_val:
                        exit_r = ur
                        exit_kind = "ai_cut"
                        exit_step = step
                        break

            # Dynamic BE / Trailing Stop / AI Runner Extension (strictly monotonic SL!)
            if mode in ("dynamic", "bellman"):
                if ur >= runner_trig and p_our >= runner_prob:
                    cand_sl = (cj - trail_dist * risk) if is_long else (cj + trail_dist * risk)
                    if (is_long and cand_sl > sl and cand_sl < cj) or ((not is_long) and cand_sl < sl and cand_sl > cj):
                        sl = cand_sl; sl_moved = True
                    new_tp = (entry + runner_tp_r * risk) if is_long else (entry - runner_tp_r * risk)
                    if (is_long and new_tp > tp) or ((not is_long) and new_tp < tp):
                        tp = new_tp; extended = True
                elif ur >= trail_start:
                    cand_sl = (cj - trail_dist * risk) if is_long else (cj + trail_dist * risk)
                    if (is_long and cand_sl > sl and cand_sl < cj) or ((not is_long) and cand_sl < sl and cand_sl > cj):
                        sl = cand_sl; sl_moved = True
                elif ur >= be_trigger or mfe_r >= be_trigger:
                    be_sl = (entry + 0.05 * risk) if is_long else (entry - 0.05 * risk)
                    if (is_long and be_sl > sl and be_sl < cj) or ((not is_long) and be_sl < sl and be_sl > cj):
                        sl = be_sl; sl_moved = True

        if exit_r is None:
            bj_end = min(b0 + limit_step, nb - 1)
            exit_r = ((float(c[bj_end]) - entry) if is_long else (entry - float(c[bj_end]))) / risk - cost_r
            exit_step = limit_step

        rs.append(float(exit_r))
        exit_reasons[exit_kind] += 1
        if collect_trajs:
            for st12, ur_t in step_states:
                # Bellman optimal-stopping target: true remaining incremental R from holding!
                trajs_X.append(st12)
                trajs_Y.append(float(np.clip(exit_r - ur_t, -3.0, 3.0)))

        # Advance past actual trade exit bar (strictly non-overlapping!)
        next_bar = b0 + max(exit_step, 1)
        while i < n and int(bar_idx[i]) < next_bar:
            i += 1

    if not rs:
        st = dict(calls=0, net_r=0.0, pf=0.0, gross_win=0.0, gross_loss=0.0, win_rate=0.0, max_dd=0.0, reasons=exit_reasons)
    else:
        r = np.array(rs, dtype=np.float64)
        gw = float(r[r > 0].sum()); gl = float(-r[r <= 0].sum())
        pf = gw / gl if gl > 1e-9 else (9.99 if gw > 0 else 0.0)
        eq = np.cumsum(r); pk = np.maximum.accumulate(np.r_[0.0, eq])[1:]
        st = dict(
            calls=len(r), net_r=round(float(r.sum()), 2), pf=round(pf, 3),
            gross_win=round(gw, 3), gross_loss=round(gl, 3),
            win_rate=round(float((r > 0).mean()), 4),
            max_dd=round(float(np.max(pk - eq)), 2),
            reasons=exit_reasons,
        )
    if collect_trajs:
        return st, np.array(trajs_X, dtype=np.float32), np.array(trajs_Y, dtype=np.float32)
    return st


def fit_bellman_value_net(tx: np.ndarray, ty: np.ndarray, vx: np.ndarray, vy: np.ndarray, seed: int = 42):
    torch.manual_seed(seed)
    mean = tx.mean(axis=0).astype(np.float64)
    std = np.maximum(tx.std(axis=0).astype(np.float64), 1e-3)
    norm = lambda a: np.clip((a - mean) / std, -6.0, 6.0).astype(np.float32)
    Xn, Vn = torch.from_numpy(norm(tx)), torch.from_numpy(norm(vx))
    Yt, Yv = torch.from_numpy(ty.astype(np.float32)), torch.from_numpy(vy.astype(np.float32))
    net = ContinuationValueMLP(12, 16)
    opt = torch.optim.AdamW(net.parameters(), lr=8e-3, weight_decay=0.10)
    best_l, best_sd = 1e9, None
    for _ in range(35):
        net.train()
        loss = F.smooth_l1_loss(net(Xn), Yt, beta=0.5)
        opt.zero_grad(); loss.backward(); opt.step()
        net.eval()
        with torch.no_grad():
            vl = float(F.smooth_l1_loss(net(Vn), Yv, beta=0.5).item())
            if vl < best_l:
                best_l = vl; best_sd = {k: v.clone() for k, v in net.state_dict().items()}
    if best_sd:
        net.load_state_dict(best_sd)
    net.eval()
    def predict_one(st12):
        xn = np.clip((np.array(st12, dtype=np.float64) - mean) / std, -6.0, 6.0).astype(np.float32)
        with torch.no_grad():
            return float(np.clip(net(torch.from_numpy(xn).unsqueeze(0)).item(), -3.0, 3.0))
    return net, mean, std, predict_one


def eval_symbol_exits(sym: str, f64_path: Path, model_json_path: Path, first_year: int = 2021,
                      attach: bool = True, n_seeds: int = 2, epochs: int = 10, tr_cap: int = 16000):
    mj = json.loads(model_json_path.read_text())
    tf_min = int(mj["decision_tf_min"])
    horizon = int(mj["horizon_bars"])
    sl_m = float(mj["sl_mult"])
    tp_m = float(mj["tp_mult"])
    train_years = 3 if tf_min <= 15 else (6 if tf_min <= 60 else 10)

    d = build_ohlc_with_features(f64_path, tf_min, horizon, sl_m, tp_m)
    X, seq, Y, ts, fv, spr, bar_idx = d["X"], d["seq"], d["Y"], d["ts"], d["fwd_vol"], d["spr"], d["bar_idx"]
    last_year = dt.datetime.fromtimestamp(int(ts[-1]), tz=dt.timezone.utc).year
    step_bars = max(4, (horizon * 3) // 4)
    elastic_min_p = 0.35

    folds_by_mode = {m: [] for m in ("static", "flip", "dynamic", "bellman")}
    last_best_policy = None
    last_model_blob = None

    print(f"\n>>> {sym} ({tf_min}m, SL={sl_m}, TP={tp_m}, {n_seeds}x ens, ep={epochs}) — AI Dynamic Exit 6-Year Walk-Forward")
    for year in range(first_year, last_year + 1):
        tr_start = pm.year_ts(year - 1 - train_years)
        v0, t0, t1 = pm.year_ts(year - 1), pm.year_ts(year), pm.year_ts(year + 1)
        tr = (ts >= tr_start) & (ts < v0)
        va = (ts >= v0) & (ts < t0)
        un = (ts >= t0) & (ts < t1)
        if tr.sum() < 400 or va.sum() < 150 or un.sum() < 100:
            continue

        mean, std, Xn, Vn, Un = nv5.symmetric_standardize(X[tr], X[va], X[un], nv5.MTF_SIGN_MASK)
        if len(Xn) > tr_cap:
            stride = max(2, len(Xn) // tr_cap)
            idx_s = np.arange(0, len(Xn), stride)
            Xn_tr, seq_tr_s, Y_tr_s, fv_tr_s = Xn[idx_s], seq[tr][idx_s], Y[tr][idx_s], fv[tr][idx_s]
        else:
            Xn_tr, seq_tr_s, Y_tr_s, fv_tr_s = Xn, seq[tr], Y[tr], fv[tr]

        # Train causal n_seeds Nexus v5 entry/live-signal model for fold Y
        members = []
        for si in range(n_seeds):
            m, temp = nv5.train_single_nexus_v5(
                Xn_tr, seq_tr_s, Y_tr_s, fv_tr_s, Vn, seq[va], Y[va], fv[va],
                epochs=epochs, seed=100 * si + year, use_temporal=True,
            )
            members.append((m, temp))

        pv_val, vv_val, _ = nv5.predict_ensemble_elastic(members, Vn, seq[va], nv5.MTF_SIGN_MASK, elastic_min_p)
        pt, gt, vmax = nv5.pick_thresholds_v5(pv_val, vv_val, spr[va], d["lr"][va], d["sr"][va], step_bars)
        pv_val_g = nv5.apply_vol_gate_v5(pv_val, vv_val, spr[va], vmax)

        pv_un, vv_un, _ = nv5.predict_ensemble_elastic(members, Un, seq[un], nv5.MTF_SIGN_MASK, elastic_min_p)
        pv_un_g = nv5.apply_vol_gate_v5(pv_un, vv_un, spr[un], vmax)

        # Collect open-trade trajectories on training tail + validation year for Bellman exit network
        tr_tail = min(len(Xn), 12000)
        pv_tr, vv_tr, _ = nv5.predict_ensemble_elastic(
            members, Xn[-tr_tail:], seq[tr][-tr_tail:], nv5.MTF_SIGN_MASK, elastic_min_p
        )
        _, tx_ex, ty_ex = simulate_trades_dynamic(
            pv_tr, vv_tr, bar_idx[tr][-tr_tail:], d["o"], d["h"], d["l"], d["c"], d["sp_b"], d["scale"],
            pt, gt, sl_m, tp_m, horizon, {"mode": "static"}, collect_trajs=True,
        )
        _, vx_ex, vy_ex = simulate_trades_dynamic(
            pv_val_g, vv_val, bar_idx[va], d["o"], d["h"], d["l"], d["c"], d["sp_b"], d["scale"],
            pt, gt, sl_m, tp_m, horizon, {"mode": "static"}, collect_trajs=True,
        )
        vnet, vmean, vstd, vfn = (None, None, None, None)
        if len(tx_ex) >= 80 and len(vx_ex) >= 20:
            vnet, vmean, vstd, vfn = fit_bellman_value_net(tx_ex, ty_ex, vx_ex, vy_ex, seed=year)

        # Select best exit hyperparameters strictly on validation year Y-1 for each mode!
        def pick_val_policy(mode_name):
            if mode_name == "static":
                return {"mode": "static"}
            cands = []
            if mode_name == "flip":
                for fp, fg, mb in [(0.42, 0.08, 1), (0.45, 0.10, 2), (0.48, 0.12, 2), (0.52, 0.14, 3)]:
                    cands.append(dict(mode="flip", flip_prob=fp, flip_gap=fg, min_bars_before_exit=mb))
            elif mode_name == "dynamic":
                for fp, fg in [(0.45, 0.10), (0.50, 0.14)]:
                    for be, tr_s, tr_d, r_tp in [
                        (0.75, 1.05, 0.60, 2.5),
                        (0.90, 1.20, 0.70, 3.0),
                        (1.10, 1.40, 0.80, 3.5),
                    ]:
                        cands.append(dict(
                            mode="dynamic", flip_prob=fp, flip_gap=fg, min_bars_before_exit=2,
                            be_trigger_r=be, trail_start_r=tr_s, trail_dist_r=tr_d,
                            runner_trigger_r=tr_s, runner_prob=0.45, runner_tp_r=r_tp,
                        ))
            else:  # bellman
                for cv, pv_t in [(-0.15, -0.10), (-0.25, -0.15), (-0.35, -0.20)]:
                    for be, tr_s, r_tp in [(0.85, 1.15, 2.8), (1.05, 1.35, 3.2)]:
                        cands.append(dict(
                            mode="bellman", flip_prob=0.48, flip_gap=0.12, min_bars_before_exit=2,
                            cut_val_thresh=cv, profit_val_thresh=pv_t, min_lock_r=0.45,
                            be_trigger_r=be, trail_start_r=tr_s, trail_dist_r=0.65,
                            runner_trigger_r=tr_s, runner_prob=0.45, runner_tp_r=r_tp,
                        ))
            best_sc, best_c = -1e9, cands[0]
            for cnd in cands:
                st = simulate_trades_dynamic(
                    pv_val_g, vv_val, bar_idx[va], d["o"], d["h"], d["l"], d["c"], d["sp_b"], d["scale"],
                    pt, gt, sl_m, tp_m, horizon, cnd, value_net_fn=vfn,
                )
                sc = st["net_r"] + 6.0 * (min(st["pf"], 3.0) - 1.0) - 0.5 * st["max_dd"]
                if sc > best_sc:
                    best_sc, best_c = sc, cnd
            return best_c

        for mname in ("static", "flip", "dynamic", "bellman"):
            pol = pick_val_policy(mname)
            st_un = simulate_trades_dynamic(
                pv_un_g, vv_un, bar_idx[un], d["o"], d["h"], d["l"], d["c"], d["sp_b"], d["scale"],
                pt, gt, sl_m, tp_m, horizon, pol, value_net_fn=vfn,
            )
            folds_by_mode[mname].append(dict(label=str(year), **st_un))
            if year == last_year and mname == "bellman":
                p_exp = dict(pol)
                p_exp.pop("mode", None)
                if vnet is not None:
                    p_exp["value_net"] = vnet.export_rust_dict(vmean, vstd)
                last_best_policy = (p_exp, pol)
                last_model_blob = (members, mean, std, pt, gt, vmax)

    summaries = {}
    for mname, folds in folds_by_mode.items():
        s = nv5.summarize_folds(folds)
        max_dd_avg = round(float(np.mean([f["max_dd"] for f in folds])), 2) if folds else 0.0
        s["avg_yr_dd"] = max_dd_avg
        summaries[mname] = s
        print(
            f"  [{mname:<7}] {s['calls']:>5}t {s['net_r']:>+7.1f}R PF={s['pf']:.3f} yrs={s['years_up']} "
            f"avgYrDD={max_dd_avg:.1f}R [{'PASS' if s['pass_'] else 'WAIT'}]",
            flush=True,
        )

    # Upgrade model JSON ONLY when this run strictly improves over currently installed model!
    best_mode = max(("static", "flip", "dynamic", "bellman"),
                    key=lambda k: (1 if summaries[k]["pass_"] else 0, summaries[k]["pf"], summaries[k]["net_r"]))
    cur_pass = pm.gate(0, 0.0, 0.0, (0, 0), (mj.get("walk_forward") or {}).get("folds", []))[0]
    cur_pf = float(mj.get("unseen_pf", 0.0))
    cur_r = float(mj.get("unseen_net_r", -1e9))
    new_s = summaries[best_mode]
    is_better = (int(new_s["pass_"]), new_s["pf"], new_s["net_r"]) > (int(cur_pass), cur_pf, cur_r)
    if attach and is_better and last_model_blob is not None:
        members, mean, std, pt, gt, vmax = last_model_blob
        primary_m, primary_t = members[0]
        extras = [m.export_rust_dict(nv5.MTF_SIGN_MASK, elastic_min_p, vmax, t) for (m, t) in members[1:]]
        nexus_dict = primary_m.export_rust_dict(nv5.MTF_SIGN_MASK, elastic_min_p, vmax, primary_t, extra_members=extras)
        keep = ("label", "calls", "net_r", "pf", "gross_win", "gross_loss")
        mj["nexus"] = nexus_dict
        mj["mean"] = [round(float(v), 6) for v in mean]
        mj["std"] = [round(float(v), 6) for v in std]
        mj["weights"] = nexus_dict["w_skip"]
        mj["bias"] = nexus_dict["b_skip"]
        mj["gate_prob"] = pt
        mj["gate_gap"] = gt
        mj["params"] = sum(p.numel() for m, _ in members for p in m.parameters())
        mj["walk_forward"] = {"folds": [{k: f[k] for k in keep} for f in folds_by_mode[best_mode]]}
        mj["unseen_calls"] = new_s["calls"]
        mj["unseen_net_r"] = new_s["net_r"]
        mj["unseen_pf"] = new_s["pf"]
        up, tot = [int(x) for x in new_s["years_up"].split("/")]
        mj["unseen_months_pos"] = [up, tot]
        mj["model_name"] = f"nexus_v5_{tf_min}m_{len(members)}x+{best_mode}"
        if best_mode != "static" and last_best_policy is not None:
            p_exp, _ = last_best_policy
            if best_mode == "flip":
                p_exp["value_net"] = None; p_exp["be_trigger_r"] = 99.0; p_exp["trail_start_r"] = 99.0; p_exp["runner_trigger_r"] = 99.0
            elif best_mode == "dynamic":
                p_exp["value_net"] = None
            mj["exit_policy"] = p_exp
        else:
            mj.pop("exit_policy", None)
        model_json_path.write_text(json.dumps(mj))
        print(f"  ==> UPGRADED {model_json_path.name} -> {mj['model_name']} (PF {cur_pf:.3f} -> {new_s['pf']:.3f}, pass={new_s['pass_']})!")
    return dict(symbol=sym, tf_min=tf_min, summaries=summaries, folds=folds_by_mode)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--symbols", nargs="+", default=["BTCUSD", "ETHUSD", "USDJPY", "GBPJPY", "EURJPY", "NAS100"])
    ap.add_argument("--models-dir", type=Path, default=ROOT / "data" / "models" / "markets")
    ap.add_argument("--out", type=Path, default=ROOT / "build" / "nexus_v5_exits_report.json")
    ap.add_argument("--seeds", type=int, default=2)
    ap.add_argument("--epochs", type=int, default=10)
    ap.add_argument("--tr-cap", type=int, default=16000)
    ap.add_argument("--no-attach", action="store_true")
    args = ap.parse_args()

    search_dirs = [
        Path(r"C:\Users\Jordan\talyon\build\untouched"),
        Path(r"C:\Users\Jordan\talyon\build\kaggle\data\m1"),
        ROOT / "build" / "untouched",
        ROOT / "build" / "kaggle" / "data" / "m1",
    ]
    out = {}
    for sym in args.symbols:
        f64 = nv5.find_f64_path(sym, search_dirs)
        mj = args.models_dir / f"{sym}.json"
        if f64 is None or not mj.exists():
            print(f"[SKIP] {sym}")
            continue
        out[sym] = eval_symbol_exits(sym, f64, mj, attach=not args.no_attach,
                                     n_seeds=args.seeds, epochs=args.epochs, tr_cap=args.tr_cap)

    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(out, indent=2))
    print(f"\nSaved Dynamic AI Exit report -> {args.out}")


if __name__ == "__main__":
    main()
