#!/usr/bin/env python3
"""Low-Capacity ("Less Understanding") vs Deep v3 Decision Model Ablation & Trainer.

Tests the core quant hypothesis: in noisy financial time series, do simpler / lower-capacity /
fewer-feature models generalize better out-of-sample than a 24 -> 128 -> 64 -> 3 (11,651-param) MLP?

Every exported model uses the exact `crates/talyon-core/src/trade_model.rs` JSON format
(zero app/schema changes required — masked features simply have 0.0 weights):
  - Linear models: `weights` (3 x 24) + `bias` (3), `w1..w3` empty
  - 1-hidden-layer bottleneck MLPs: `w1/b1/w2/b2`, `w3` empty
  - 2-hidden-layer v3 baseline: `w1/b1/w2/b2/w3/b3`

Strict 3-way chronological split per symbol (zero future leakage, zero val leakage):
  - Train  (first 60%): fit model weights & feature mean/std
  - Val    (next  20%): select regularization / early-stopping checkpoint
  - Unseen (final 20%): evaluated ONCE — true out-of-sample log-loss, Win Rate, Net R, PF, MaxDD
"""

from __future__ import annotations

import argparse
import json
import math
import os
import sys
import warnings
from pathlib import Path

import numpy as np
from sklearn.linear_model import LogisticRegression

warnings.filterwarnings("ignore")

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import train_gpu as base_mod  # noqa: E402

FEATURE_NAMES = [
    "r1", "r4", "r16", "d_ema21", "rsi", "body_pol", "hour", "ibs",
    "e9_21", "e21_50", "d_vwap", "flow3", "vol_reg", "pd_pos", "fvg_bias", "eng_wick",
    "e50_200", "d_ema200", "don20", "don50", "sess_n", "mom_acc", "rng_exp", "vwap_mom",
]

# Feature masks (indices into the 24-feature vector in trade_model.rs)
MASK_MINIMAL_4 = [1, 2, 5, 12]                         # r4, r16, body_pol, vol_reg
MASK_PRICE_ACTION_8 = [0, 1, 2, 5, 7, 12, 22, 20]      # r1, r4, r16, body_pol, ibs, vol_reg, rng_exp, sess_n
MASK_STRUCTURE_10 = [1, 2, 5, 11, 12, 13, 18, 19, 20, 22]  # price + flow3 + vol + pd + don20/50 + session
MASK_ALL_24 = list(range(24))


def softmax(z: np.ndarray) -> np.ndarray:
    z = z - z.max(axis=1, keepdims=True)
    e = np.exp(z)
    return e / e.sum(axis=1, keepdims=True)


def eval_probs(P: np.ndarray, Y: np.ndarray, lr_: np.ndarray, sr_: np.ndarray, step_bars: int):
    ll = float(-np.log(np.maximum(P[np.arange(len(Y)), Y], 1e-12)).mean())
    acc = float((P.argmax(axis=1) == Y).mean())

    def sim(p_thr: float, gap_thr: float):
        part = np.sort(P, axis=1)
        top, sec = part[:, -1], part[:, -2]
        pred = P.argmax(axis=1)
        called = (top >= p_thr) & ((top - sec) >= gap_thr) & (pred != 2)
        calls = wins = 0
        gw = gl = eq = peak = max_dd = 0.0
        i = 0
        n = len(Y)
        while i < n:
            if called[i]:
                r = float(lr_[i] if pred[i] == 0 else sr_[i])
                calls += 1
                if r > 0:
                    wins += 1
                    gw += r
                else:
                    gl += -r
                eq += r
                if eq > peak:
                    peak = eq
                dd = peak - eq
                if dd > max_dd:
                    max_dd = dd
                i += step_bars
            else:
                i += 1
        pf = gw / gl if gl > 1e-9 else (9.99 if gw > 0 else 0.0)
        return calls, (wins / calls if calls else 0.0), gw - gl, pf, max_dd

    return ll, acc, sim(0.45, 0.08), sim(0.50, 0.10), sim(0.55, 0.12)


def split_3way(groups):
    tx, ty = [], []
    vx, vy, vlr, vsr = [], [], [], []
    ux, uy, ulr, usr = [], [], [], []
    for X, Y, lr_, sr_, _cr in groups:
        if len(X) < 150:
            continue
        c1 = int(len(X) * 0.60)
        c2 = int(len(X) * 0.80)
        tx.append(X[:c1]); ty.append(Y[:c1])
        vx.append(X[c1:c2]); vy.append(Y[c1:c2]); vlr.append(lr_[c1:c2]); vsr.append(sr_[c1:c2])
        ux.append(X[c2:]); uy.append(Y[c2:]); ulr.append(lr_[c2:]); usr.append(sr_[c2:])
    return (
        np.concatenate(tx), np.concatenate(ty),
        np.concatenate(vx), np.concatenate(vy), np.concatenate(vlr), np.concatenate(vsr),
        np.concatenate(ux), np.concatenate(uy), np.concatenate(ulr), np.concatenate(usr),
    )


def fit_linear_candidate(
    name: str, mask: list[int], penalty: str, c_grid: list[float],
    Xn, ty, Vn, vy, vlr, vsr, Un, uy, ulr, usr, step_bars: int,
):
    best = None
    for C in c_grid:
        solver = "saga" if penalty == "l1" else "lbfgs"
        kwargs = dict(C=C, max_iter=400, random_state=42, solver=solver)
        if penalty == "l1":
            kwargs["l1_ratio"] = 1.0
        clf = LogisticRegression(**kwargs)
        clf.fit(Xn[:, mask], ty)
        vp = clf.predict_proba(Vn[:, mask])
        vll, vacc, vc45, vc50, vc55 = eval_probs(vp, vy, vlr, vsr, step_bars)
        if best is None or vll < best["vll"]:
            best = dict(C=C, clf=clf, vll=vll, vacc=vacc, vc45=vc45, vc50=vc50, vc55=vc55)

    clf = best["clf"]
    # Expand back into full 3 x 24 matrix (masked features = 0.0) for drop-in Rust compatibility
    W_full = np.zeros((3, 24), dtype=np.float64)
    W_full[:, mask] = clf.coef_
    b_full = clf.intercept_.astype(np.float64)
    nonzero_feats = int(np.sum(np.any(np.abs(W_full) > 1e-4, axis=0)))
    active_params = int(np.sum(np.abs(W_full) > 1e-4)) + 3

    up = softmax(Un @ W_full.T + b_full)
    ull, uacc, uc45, uc50, uc55 = eval_probs(up, uy, ulr, usr, step_bars)
    return dict(
        name=name,
        kind="linear",
        C=best["C"],
        mask=mask,
        nonzero_feats=nonzero_feats,
        params=active_params,
        W=W_full,
        b=b_full,
        vll=best["vll"],
        ull=ull,
        uacc=uacc,
        vc45=best["vc45"],
        uc45=uc45,
        uc50=uc50,
        uc55=uc55,
    )


def fit_mlp_1layer(
    name: str, mask: list[int], hidden: int, wd: float, dropout: float, epochs: int,
    Xn, ty, Vn, vy, vlr, vsr, Un, uy, ulr, usr, step_bars: int,
):
    rng = np.random.default_rng(42)
    Xm = Xn[:, mask].astype(np.float32)
    Vm = Vn[:, mask].astype(np.float32)
    Um = Un[:, mask].astype(np.float32)
    f_m = len(mask)

    W1 = rng.normal(0.0, math.sqrt(2.0 / f_m), size=(hidden, f_m)).astype(np.float32)
    b1 = np.zeros(hidden, dtype=np.float32)
    W2 = rng.normal(0.0, math.sqrt(2.0 / hidden), size=(3, hidden)).astype(np.float32)
    b2 = np.zeros(3, dtype=np.float32)
    params = [W1, b1, W2, b2]
    ms = [np.zeros_like(p) for p in params]
    vs = [np.zeros_like(p) for p in params]
    step = 0
    lr0 = 1.5e-3
    batch = 1024
    best_vll = 1e9
    best_params = None
    best_v = None
    stale = 0
    keep = 1.0 - dropout

    for ep in range(1, epochs + 1):
        lr = lr0 * (ep / 3.0) if ep <= 3 else lr0 * (0.05 + 0.95 * 0.5 * (1.0 + math.cos(math.pi * (ep - 3) / max(epochs - 3, 1))))
        order = rng.permutation(len(Xm))
        for s in range(0, len(order), batch):
            idx = order[s:s + batch]
            xb, yb = Xm[idx], ty[idx]
            bs = len(idx)
            z1 = xb @ params[0].T + params[1]
            a1 = np.maximum(0.0, z1)
            if dropout > 0:
                m1 = (rng.random(a1.shape, dtype=np.float32) < keep).astype(np.float32) / keep
                a1 *= m1
            logits = a1 @ params[2].T + params[3]
            p = softmax(logits)
            p[np.arange(bs), yb] -= 1.0
            dz2 = p / bs
            gW2 = dz2.T @ a1
            gb2 = dz2.sum(axis=0)
            da1 = dz2 @ params[2]
            if dropout > 0:
                da1 *= m1
            dz1 = da1 * (z1 > 0.0)
            gW1 = dz1.T @ xb
            gb1 = dz1.sum(axis=0)
            grads = [gW1, gb1, gW2, gb2]
            gn = math.sqrt(sum(float(np.sum(g * g)) for g in grads))
            if gn > 5.0:
                grads = [g * (5.0 / gn) for g in grads]
            step += 1
            bc1, bc2 = 1.0 - 0.9 ** step, 1.0 - 0.999 ** step
            for pi in range(4):
                ms[pi] = 0.9 * ms[pi] + 0.1 * grads[pi]
                vs[pi] = 0.999 * vs[pi] + 0.001 * (grads[pi] * grads[pi])
                upd = lr * (ms[pi] / bc1) / (np.sqrt(vs[pi] / bc2) + 1e-8)
                if pi in (0, 2):
                    params[pi] *= (1.0 - lr * wd)
                params[pi] -= upd

        vp = softmax(np.maximum(0.0, Vm @ params[0].T + params[1]) @ params[2].T + params[3])
        vll, vacc, vc45, vc50, vc55 = eval_probs(vp, vy, vlr, vsr, step_bars)
        if vll < best_vll - 1e-5:
            best_vll = vll
            best_params = [p.copy() for p in params]
            best_v = (vll, vacc, vc45, vc50, vc55)
            stale = 0
        else:
            stale += 1
            if stale >= 10 and ep >= 15:
                break

    W1b, b1b, W2b, b2b = best_params
    W1_full = np.zeros((hidden, 24), dtype=np.float64)
    W1_full[:, mask] = W1b
    up = softmax(np.maximum(0.0, Un @ W1_full.T + b1b) @ W2b.T + b2b)
    ull, uacc, uc45, uc50, uc55 = eval_probs(up, uy, ulr, usr, step_bars)
    return dict(
        name=name,
        kind="mlp1",
        mask=mask,
        nonzero_feats=f_m,
        params=int(hidden * f_m + hidden + 3 * hidden + 3),
        W1=W1_full, b1=b1b.astype(np.float64),
        W2=W2b.astype(np.float64), b2=b2b.astype(np.float64),
        vll=best_v[0],
        ull=ull,
        uacc=uacc,
        vc45=best_v[2],
        uc45=uc45,
        uc50=uc50,
        uc55=uc55,
    )


def fit_mlp_2layer_v3(
    name: str, h1: int, h2: int, wd: float, dropout: float, epochs: int,
    Xn, ty, Vn, vy, vlr, vsr, Un, uy, ulr, usr, step_bars: int,
):
    rng = np.random.default_rng(42)
    X32, V32, U32 = Xn.astype(np.float32), Vn.astype(np.float32), Un.astype(np.float32)
    W1 = rng.normal(0.0, math.sqrt(2.0 / 24), size=(h1, 24)).astype(np.float32)
    b1 = np.zeros(h1, dtype=np.float32)
    W2 = rng.normal(0.0, math.sqrt(2.0 / h1), size=(h2, h1)).astype(np.float32)
    b2 = np.zeros(h2, dtype=np.float32)
    W3 = rng.normal(0.0, math.sqrt(2.0 / h2), size=(3, h2)).astype(np.float32)
    b3 = np.zeros(3, dtype=np.float32)
    params = [W1, b1, W2, b2, W3, b3]
    ms = [np.zeros_like(p) for p in params]
    vs = [np.zeros_like(p) for p in params]
    step = 0
    lr0 = 1.5e-3
    batch = 1024
    best_vll = 1e9
    best_params = None
    best_v = None
    stale = 0
    keep = 1.0 - dropout

    for ep in range(1, epochs + 1):
        lr = lr0 * (ep / 3.0) if ep <= 3 else lr0 * (0.04 + 0.96 * 0.5 * (1.0 + math.cos(math.pi * (ep - 3) / max(epochs - 3, 1))))
        order = rng.permutation(len(X32))
        for s in range(0, len(order), batch):
            idx = order[s:s + batch]
            xb, yb = X32[idx], ty[idx]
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
            p = softmax(logits)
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

        vp = softmax(np.maximum(0.0, np.maximum(0.0, V32 @ params[0].T + params[1]) @ params[2].T + params[3]) @ params[4].T + params[5])
        vll, vacc, vc45, vc50, vc55 = eval_probs(vp, vy, vlr, vsr, step_bars)
        if vll < best_vll - 1e-5:
            best_vll = vll
            best_params = [p.copy() for p in params]
            best_v = (vll, vacc, vc45, vc50, vc55)
            stale = 0
        else:
            stale += 1
            if stale >= 10 and ep >= 18:
                break

    W1b, b1b, W2b, b2b, W3b, b3b = best_params
    up = softmax(np.maximum(0.0, np.maximum(0.0, U32 @ W1b.T + b1b) @ W2b.T + b2b) @ W3b.T + b3b)
    ull, uacc, uc45, uc50, uc55 = eval_probs(up, uy, ulr, usr, step_bars)
    return dict(
        name=name,
        kind="mlp2",
        mask=MASK_ALL_24,
        nonzero_feats=24,
        params=int(h1 * 24 + h1 + h2 * h1 + h2 + 3 * h2 + 3),
        W1=W1b.astype(np.float64), b1=b1b.astype(np.float64),
        W2=W2b.astype(np.float64), b2=b2b.astype(np.float64),
        W3=W3b.astype(np.float64), b3=b3b.astype(np.float64),
        vll=best_v[0],
        ull=ull,
        uacc=uacc,
        vc45=best_v[2],
        uc45=uc45,
        uc50=uc50,
        uc55=uc55,
    )


def export_model_json(res: dict, mean: np.ndarray, std: np.ndarray, profile: str, symbols: list[str], samples: int, holdout: int, base_ll: float):
    obj = {
        "mean": [round(float(v), 6) for v in mean],
        "std": [round(float(v), 6) for v in std],
        "weights": [],
        "bias": [],
        "w1": [],
        "b1": [],
        "w2": [],
        "b2": [],
        "w3": [],
        "b3": [],
        "samples": int(samples),
        "holdout": int(holdout),
        "holdout_logloss": round(float(res["ull"]), 6),
        "baseline_logloss": round(float(base_ll), 6),
        "holdout_accuracy": round(float(res["uacc"]), 4),
        "holdout_calls": int(res["uc45"][0]),
        "holdout_win_rate": round(float(res["uc45"][1]), 4),
        "holdout_net_r": round(float(res["uc45"][2]), 2),
        "holdout_pf": round(float(res["uc45"][3]), 3),
        "holdout_high_conf_calls": int(res["uc55"][0]),
        "holdout_high_conf_net_r": round(float(res["uc55"][2]), 2),
        "holdout_high_conf_pf": round(float(res["uc55"][3]), 3),
        "feature_version": 3,
        "params": int(res["params"]),
        "profile": profile,
        "symbols": symbols,
        "device": f"LowCapacityAblation-{res['name']}",
        "note": f"Selected via strict 3-way chronological holdout: {res['name']} ({res['nonzero_feats']} active features, {res['params']} params).",
    }
    if res["kind"] == "linear":
        obj["weights"] = [round(float(v), 6) for v in res["W"].ravel()]
        obj["bias"] = [round(float(v), 6) for v in res["b"]]
    elif res["kind"] == "mlp1":
        obj["w1"] = [round(float(v), 6) for v in res["W1"].ravel()]
        obj["b1"] = [round(float(v), 6) for v in res["b1"]]
        obj["w2"] = [round(float(v), 6) for v in res["W2"].ravel()]
        obj["b2"] = [round(float(v), 6) for v in res["b2"]]
    else:
        obj["w1"] = [round(float(v), 6) for v in res["W1"].ravel()]
        obj["b1"] = [round(float(v), 6) for v in res["b1"]]
        obj["w2"] = [round(float(v), 6) for v in res["W2"].ravel()]
        obj["b2"] = [round(float(v), 6) for v in res["b2"]]
        obj["w3"] = [round(float(v), 6) for v in res["W3"].ravel()]
        obj["b3"] = [round(float(v), 6) for v in res["b3"]]
    return obj


def run_benchmark(profile: str, groups: list, symbols: list[str], step_bars: int, out_dir: Path | None):
    tx, ty, vx, vy, vlr, vsr, ux, uy, ulr, usr = split_3way(groups)
    mean = tx.mean(axis=0).astype(np.float64)
    std = np.maximum(tx.std(axis=0).astype(np.float64), 1e-3)
    Xn = (tx - mean) / std
    Vn = (vx - mean) / std
    Un = (ux - mean) / std

    counts = np.bincount(ty, minlength=3).astype(np.float64) / len(ty)
    vbase = float(-np.log(np.maximum(counts[vy], 1e-12)).mean())
    ubase = float(-np.log(np.maximum(counts[uy], 1e-12)).mean())

    print(f"\n================ {profile.upper()} ABLATION (N_train={len(tx)}, N_val={len(vx)}, N_unseen={len(ux)}, {len(symbols)} series) ================")
    print(f"Baseline (class priors) logloss: val={vbase:.4f}, unseen={ubase:.4f}\n")

    results = [
        fit_linear_candidate("L0_Minimal_4f_Linear", MASK_MINIMAL_4, "l2", [0.001, 0.01, 0.1, 1.0], Xn, ty, Vn, vy, vlr, vsr, Un, uy, ulr, usr, step_bars),
        fit_linear_candidate("L1_PriceAction_8f_Linear", MASK_PRICE_ACTION_8, "l2", [0.001, 0.01, 0.1, 1.0], Xn, ty, Vn, vy, vlr, vsr, Un, uy, ulr, usr, step_bars),
        fit_linear_candidate("L2_Structure_10f_Linear", MASK_STRUCTURE_10, "l2", [0.001, 0.01, 0.1, 1.0], Xn, ty, Vn, vy, vlr, vsr, Un, uy, ulr, usr, step_bars),
        fit_linear_candidate("L3_SparseL1_24f_Linear", MASK_ALL_24, "l1", [0.002, 0.01, 0.05, 0.2], Xn, ty, Vn, vy, vlr, vsr, Un, uy, ulr, usr, step_bars),
        fit_linear_candidate("L4_RidgeL2_24f_Linear", MASK_ALL_24, "l2", [0.0005, 0.005, 0.05, 0.5], Xn, ty, Vn, vy, vlr, vsr, Un, uy, ulr, usr, step_bars),
        fit_mlp_1layer("L5_PriceAction_8f_MLP12", MASK_PRICE_ACTION_8, 12, wd=0.10, dropout=0.25, epochs=45, Xn=Xn, ty=ty, Vn=Vn, vy=vy, vlr=vlr, vsr=vsr, Un=Un, uy=uy, ulr=ulr, usr=usr, step_bars=step_bars),
        fit_mlp_1layer("L6_Bottleneck_24f_MLP16", MASK_ALL_24, 16, wd=0.12, dropout=0.30, epochs=45, Xn=Xn, ty=ty, Vn=Vn, vy=vy, vlr=vlr, vsr=vsr, Un=Un, uy=uy, ulr=ulr, usr=usr, step_bars=step_bars),
        fit_mlp_2layer_v3("L7_CurrentV3_128x64_MLP", 128, 64, wd=0.06, dropout=0.30, epochs=45, Xn=Xn, ty=ty, Vn=Vn, vy=vy, vlr=vlr, vsr=vsr, Un=Un, uy=uy, ulr=ulr, usr=usr, step_bars=step_bars),
    ]

    hdr = f"{'Model':<26} {'Feats':>5} {'Params':>6} | {'Val dLL':>8} {'Unseen dLL':>10} | {'@0.45 Calls':>11} {'WR%':>6} {'NetR':>8} {'PF':>5} {'MaxDD':>6} | {'@0.50 Calls':>11} {'NetR':>7} {'PF':>5}"
    print(hdr)
    print("-" * len(hdr))
    for r in results:
        c45, c50 = r["uc45"], r["uc50"]
        print(
            f"{r['name']:<26} {r['nonzero_feats']:>5} {r['params']:>6} | "
            f"{vbase - r['vll']:>+8.5f} {ubase - r['ull']:>+10.5f} | "
            f"{c45[0]:>11} {c45[1]*100:>5.1f}% {c45[2]:>+8.2f} {c45[3]:>5.2f} {c45[4]:>6.1f} | "
            f"{c50[0]:>11} {c50[2]:>+7.2f} {c50[3]:>5.2f}"
        )

    # Show top feature weights of L3 Sparse L1 so we see which indicators actually survive!
    l3 = results[3]
    imp = np.max(np.abs(l3["W"]), axis=0)
    top_idx = np.argsort(imp)[::-1]
    kept = [(FEATURE_NAMES[i], round(float(imp[i]), 4)) for i in top_idx if imp[i] > 1e-4]
    dropped = [FEATURE_NAMES[i] for i in top_idx if imp[i] <= 1e-4]
    print(f"\n  L3 Sparse L1 (C={l3['C']}) kept {len(kept)}/24 features: {kept[:10]}")
    if dropped:
        print(f"  L3 Sparse L1 ZEROED OUT ({len(dropped)}): {dropped}")

    # Pick best by strict validation log-loss (so unseen test stays 100% honest)
    best_val = min(results, key=lambda r: r["vll"])
    best_unseen = min(results, key=lambda r: r["ull"])
    print(f"\n  Best on VAL (honest selector): {best_val['name']} (unseen dLL={ubase - best_val['ull']:+.5f}, PF@0.45={best_val['uc45'][3]:.2f}, NetR={best_val['uc45'][2]:+.2f})")
    print(f"  Best on UNSEEN (oracle check): {best_unseen['name']} (unseen dLL={ubase - best_unseen['ull']:+.5f}, PF@0.45={best_unseen['uc45'][3]:.2f}, NetR={best_unseen['uc45'][2]:+.2f})")

    if out_dir is not None:
        out_dir.mkdir(parents=True, exist_ok=True)
        # Export the honest val-selected winner + the best low-capacity linear model for comparison
        best_lin = min([r for r in results if r["kind"] == "linear"], key=lambda r: r["vll"])
        for tag, cand in [(f"{profile}_best.json", best_val), (f"{profile}_minimal.json", best_lin)]:
            payload = export_model_json(cand, mean, std, profile, symbols, len(tx) + len(vx), len(ux), ubase)
            (out_dir / tag).write_text(json.dumps(payload), encoding="utf-8")
            print(f"  Exported {out_dir / tag} ({cand['name']}, {cand['params']} params)")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--data-dir", type=Path, default=Path(os.environ.get("TALYON_DATA_DIR", str(ROOT / "data"))))
    ap.add_argument("--out-dir", type=Path, default=None)
    ap.add_argument("--profile", choices=["all", "swing", "scalp"], default="all")
    args = ap.parse_args()

    bars_dir = args.data_dir / "bars"

    if args.profile in ("all", "swing"):
        groups, used = [], []
        for name in base_mod.PROMOTED_H1:
            p = bars_dir / f"{name}_h1_broker_time.csv"
            if not p.exists():
                continue
            bars = base_mod.read_csv_bars(p)
            g = base_mod.compute_features_and_triple_barrier(bars, horizon=16, sl_atr=1.5, tp_atr=2.0)
            groups.append(g); used.append(name.upper())
        for name in base_mod.PROMOTED_D1:
            p = bars_dir / f"{name}_d1_broker_time.csv"
            if not p.exists():
                continue
            bars = base_mod.read_csv_bars(p)
            g = base_mod.compute_features_and_triple_barrier(bars, horizon=12, sl_atr=1.5, tp_atr=2.0)
            groups.append(g); used.append(f"{name.upper()}_D1")
        if groups:
            run_benchmark("swing", groups, used, step_bars=12, out_dir=args.out_dir)

    if args.profile in ("all", "scalp"):
        groups, used = [], []
        for sym, fname, extra in [("XAUUSD", "xauusd_m5.csv", 0.07), ("BTCUSD", "btcusd_m5.csv", 2.0)]:
            p = args.data_dir / fname
            if not p.exists():
                continue
            bars = base_mod.read_csv_bars(p)
            g = base_mod.compute_features_and_triple_barrier(bars, horizon=16, sl_atr=1.8, tp_atr=2.7, extra_cost=extra)
            groups.append(g); used.append(f"{sym}_M5")
        if groups:
            run_benchmark("scalp", groups, used, step_bars=12, out_dir=args.out_dir)


if __name__ == "__main__":
    main()
