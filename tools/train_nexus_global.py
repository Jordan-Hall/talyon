#!/usr/bin/env python3
"""From-Scratch Pooled 14-Market Global `swing.json` & `scalp.json` Trainer (Talyon Nexus v5).

Replaces the legacy 24->128->64->3 MLP (`swing.json` failed 2021-2026 walk-forward at -43.4R, PF 0.97)
with a 100% from-scratch **Talyon Nexus v5** global model:
  - Exact 24 causal features matching `crates/talyon-core/src/trade_model.rs`
  - Exact Bid/Ask Sign-Equivariance (including `mean[7] = 0.5` for `ibs`, unsigned `vwap_mom`)
  - 4-Head Static DeepSeek Engram + 2-Head Temporal Engram + Dory 2.0 Temporal GDP (8-bar sequence)
  - Dory 2.0 Elastic Latent Recurrence (K=1..4 + Depth Distillation)
  - 3-Seed Bagged Ensemble + Post-Hoc Validation Temperature Calibration
  - Strictly honest yearly walk-forward (2021-2026) with zero peeking + real spreads (incl. 2 bps crypto)

Exports drop-in `data/models/swing.json` and `data/models/scalp.json` with `walk_forward.folds`,
`gate_prob`, `gate_gap`, and `nexus` directly executed by `crates/talyon-core/src/trade_model.rs`!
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

warnings.filterwarnings("ignore")
torch.set_num_threads(1)

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import train_gpu as tg  # noqa: E402
import train_per_market_mtf as pm  # noqa: E402
import train_nexus_v5 as nv5  # noqa: E402

# Exact Bid/Ask sign-equivariance mask for the 24 features of `trade_model.rs`:
# Signed (-1): r1, r4, r16, d_ema21, rsi, body, ibs(centered at 0.5), e9_21, e21_50,
#              d_vwap, flow3, pd_pos, fvg_b, eng_wick, e50_200, d_ema200, d20, d50, mom_acc
# Unsigned (+1): hour(6), vol_reg(12), sess_n(20), rng_exp(22), vwap_mom(23 = sign(c-vwap)*r4)
GLOBAL_SIGN_MASK = np.array([
    -1.0, -1.0, -1.0, -1.0, -1.0, -1.0,  1.0, -1.0,
    -1.0, -1.0, -1.0, -1.0,  1.0, -1.0, -1.0, -1.0,
    -1.0, -1.0, -1.0, -1.0,  1.0, -1.0,  1.0,  1.0,
], dtype=np.float32)

GLOBAL_ENGRAM_GROUPS = [
    [0, 1, 5, 11],    # Head 0: short-term return + candle body + 3-bar flow
    [8, 9, 16, 17],   # Head 1: EMA stack trend structure (9/21/50/200)
    [10, 13, 18, 19], # Head 2: VWAP + Prior-Day + Donchian 20/50 range position
    [6, 12, 20, 22],  # Head 3: session x hour x volatility/range expansion regime
]
GLOBAL_ENGRAM_SEEDS = [131, 257, 521, 1031]

PROFILE_SPECS = {
    "swing": dict(tf_min=60, horizon=16, sl_atr=1.5, tp_atr=2.25, step_bars=12, train_years=6),
    "scalp": dict(tf_min=15, horizon=12, sl_atr=1.8, tp_atr=2.70, step_bars=8,  train_years=3),
}


def resample_bars_with_seq(f64_path: Path, tf_min: int):
    """Build resampled bars `(time, o, h, l, c, vol, spread)` + matching 6-feat bar array."""
    sym = f64_path.stem
    m = np.fromfile(f64_path, dtype=np.float64).reshape(-1, 11).copy()
    if sym in nv5.TRADE_ONLY_MARKETS:
        m[:, 9] = np.maximum(m[:, 9], m[:, 4] * (nv5.CRYPTO_RT_BPS * 1e-4))
    ts = m[:, 0].astype(np.int64)
    step = tf_min * 60
    b = ts // step
    s = np.flatnonzero(np.r_[True, b[1:] != b[:-1]])
    e = np.r_[s[1:] - 1, len(ts) - 1]
    t_b = b[s] * step
    o_b = m[s, 1]
    h_b = np.maximum.reduceat(m[:, 2], s)
    l_b = np.minimum.reduceat(m[:, 3], s)
    c_b = m[e, 4]
    tk_b = np.maximum(np.add.reduceat(m[:, 5], s), 1.0)
    sp_b = np.add.reduceat(m[:, 9] * m[:, 5], s) / tk_b

    # Exact 6-feat bar sequence matching Rust `nexus_kernel::extract_bar_sequence`
    nb = len(t_b)
    rng_b = np.maximum(h_b - l_b, 1e-9)
    cs_r = np.cumsum(rng_b)
    cs_v = np.cumsum(tk_b)
    idx_ar = np.arange(nb)
    w_lo = np.maximum(0, idx_ar - 19)
    cnt = (idx_ar - w_lo + 1).astype(np.float64)
    rm20 = np.maximum((cs_r - np.where(w_lo > 0, cs_r[np.maximum(w_lo - 1, 0)], 0.0)) / cnt, 1e-9)
    vm20 = np.maximum((cs_v - np.where(w_lo > 0, cs_v[np.maximum(w_lo - 1, 0)], 0.0)) / cnt, 1.0)
    prev_c = np.empty_like(c_b); prev_c[0] = o_b[0]; prev_c[1:] = c_b[:-1]
    ln2 = math.log(2.0)
    bar_f = np.column_stack([
        np.clip((c_b - prev_c) / rm20, -6.0, 6.0),
        np.clip((c_b - o_b) / rng_b, -1.0, 1.0),
        np.clip((c_b - l_b) / rng_b - 0.5, -0.5, 0.5),
        np.clip(((np.minimum(o_b, c_b) - l_b) - (h_b - np.maximum(o_b, c_b))) / rng_b, -1.0, 1.0),
        np.clip(np.log1p(rng_b / rm20) - ln2, -1.0, 3.0),
        np.clip(np.log1p(tk_b / vm20) - ln2, -1.0, 3.0),
    ]).astype(np.float32)

    bars = list(zip(t_b.tolist(), o_b.tolist(), h_b.tolist(), l_b.tolist(), c_b.tolist(), tk_b.tolist(), sp_b.tolist()))
    return bars, bar_f, h_b, l_b, rm20


def build_symbol_series(f64_path: Path, spec: dict):
    bars, bar_f, h_b, l_b, rm20 = resample_bars_with_seq(f64_path, spec["tf_min"])
    X, Y, lr_, sr_, _ = tg.compute_features_and_triple_barrier(
        bars, spec["horizon"], spec["sl_atr"], spec["tp_atr"]
    )
    idx = np.array(tg.compute_features_and_triple_barrier.last_idx, dtype=np.int64)
    keep = idx >= nv5.SEQ_LEN
    idx = idx[keep]
    X, Y, lr_, sr_ = X[keep], Y[keep], lr_[keep], sr_[keep]
    ts = np.array([bars[i][0] for i in idx], dtype=np.int64)

    offs = np.arange(-(nv5.SEQ_LEN - 1), 1, dtype=np.int64)
    seq = bar_f[idx[:, None] + offs[None, :]]

    # Dimensionless forward volatility target: log1p(fwd_range / rm20)
    fwd_hi = np.full(len(idx), -1e18, dtype=np.float64)
    fwd_lo = np.full(len(idx), 1e18, dtype=np.float64)
    for step in range(1, spec["horizon"] + 1):
        j = idx + step
        fwd_hi = np.maximum(fwd_hi, h_b[j])
        fwd_lo = np.minimum(fwd_lo, l_b[j])
    fwd_vol = np.clip(np.log1p((fwd_hi - fwd_lo) / np.maximum(rm20[idx], 1e-9)), 0.0, 6.0).astype(np.float32)
    return X, seq, Y, lr_, sr_, ts, fwd_vol


def global_symmetric_standardize(tx: np.ndarray, vx: np.ndarray, ux_list: list[np.ndarray]):
    mean = tx.mean(axis=0).astype(np.float64)
    mean = np.where(GLOBAL_SIGN_MASK < 0.0, 0.0, mean)
    mean[7] = 0.5  # Exact symmetry center for IBS = (close - low) / range in [0, 1]
    std = np.maximum(np.sqrt(np.mean((tx - mean) ** 2, axis=0)), 1e-3).astype(np.float64)
    norm = lambda a: np.clip((a - mean) / std, -8.0, 8.0).astype(np.float32)
    return mean, std, norm(tx), norm(vx), [norm(u) for u in ux_list]


def trade_series(P, lr_, sr_, pt: float, gt: float, step_bars: int):
    part = np.sort(P, axis=1)
    pred = P.argmax(axis=1)
    called = (part[:, -1] >= pt) & ((part[:, -1] - part[:, -2]) >= gt) & (pred != 2)
    out, i = [], 0
    while i < len(P):
        if called[i]:
            out.append(float(lr_[i] if pred[i] == 0 else sr_[i]))
            i += step_bars
        else:
            i += 1
    return out


def pick_global_gate(val_per_sym, step_bars: int):
    best_score, best_cfg = -1e9, (0.46, 0.10)
    for pt in (0.42, 0.45, 0.48, 0.52, 0.56):
        for gt in (0.08, 0.12, 0.16):
            rs = []
            for P, lr_, sr_ in val_per_sym:
                rs.extend(trade_series(P, lr_, sr_, pt, gt, step_bars))
            if len(rs) < 40:
                continue
            r = np.array(rs)
            gw = float(r[r > 0].sum())
            gl = float(-r[r <= 0].sum())
            pf = gw / gl if gl > 1e-9 else 0.0
            net = float(r.sum())
            score = (min(pf, 3.0) - 1.0) * math.log1p(len(r))
            if net < 0:
                score -= 0.02 * abs(net)
            if score > best_score:
                best_score, best_cfg = score, (pt, gt)
    return best_cfg


def run_profile(profile: str, symbols: list[str], first_year: int, n_seeds: int, epochs: int, out_dir: Path):
    spec = PROFILE_SPECS[profile]
    search_dirs = [
        Path(r"C:\Users\Jordan\talyon\build\untouched"),
        Path(r"C:\Users\Jordan\talyon\build\kaggle\data\m1"),
        ROOT / "build" / "untouched",
        ROOT / "build" / "kaggle" / "data" / "m1",
    ]
    print(f"\n{'='*98}\nTALYON NEXUS v5 GLOBAL `{profile}.json` ({spec['tf_min']}m, SL={spec['sl_atr']}, TP={spec['tp_atr']}) | {len(symbols)} markets\n{'='*98}")
    data = {}
    for sym in symbols:
        p = nv5.find_f64_path(sym, search_dirs)
        if p is None:
            continue
        data[sym] = build_symbol_series(p, spec)
        print(f"  loaded {sym:<7}: {len(data[sym][0]):>7,} samples", flush=True)

    last_year = max(dt.datetime.fromtimestamp(int(d[5][-1]), tz=dt.timezone.utc).year for d in data.values())
    folds = []
    last_export = None
    elastic_min_p = 0.35
    # Balanced uniform de-overlap per market (14 x 3,000 = 42,000 balanced samples; val/test stay 100% full!)
    max_train_per_sym = 3000

    for year in range(first_year, last_year + 1):
        t0_yr = time.time()
        tr_start = pm.year_ts(year - 1 - spec["train_years"])
        v0, t0, t1 = pm.year_ts(year - 1), pm.year_ts(year), pm.year_ts(year + 1)

        tx_l, tsq_l, ty_l, tv_l = [], [], [], []
        vx_l, vsq_l, vy_l, vv_l = [], [], [], []
        val_slices, un_slices = [], []
        for sym, (X, seq, Y, lr_, sr_, ts, fv) in data.items():
            mtr = (ts >= tr_start) & (ts < v0)
            mva = (ts >= v0) & (ts < t0)
            mun = (ts >= t0) & (ts < t1)
            if mtr.sum() >= 300:
                idx_tr = np.flatnonzero(mtr)
                if len(idx_tr) > max_train_per_sym:
                    stride = max(2, len(idx_tr) // max_train_per_sym)
                    idx_tr = idx_tr[::stride][:max_train_per_sym]
                tx_l.append(X[idx_tr]); tsq_l.append(seq[idx_tr]); ty_l.append(Y[idx_tr]); tv_l.append(fv[idx_tr])
            if mva.sum() >= 150:
                vx_l.append(X[mva]); vsq_l.append(seq[mva]); vy_l.append(Y[mva]); vv_l.append(fv[mva])
                val_slices.append((sym, X[mva], seq[mva], lr_[mva], sr_[mva]))
            if mun.sum() >= 100:
                un_slices.append((sym, X[mun], seq[mun], Y[mun], lr_[mun], sr_[mun]))

        tx = np.concatenate(tx_l); tsq = np.concatenate(tsq_l); ty = np.concatenate(ty_l); tv = np.concatenate(tv_l)
        vx = np.concatenate(vx_l); vsq = np.concatenate(vsq_l); vy = np.concatenate(vy_l); vv = np.concatenate(vv_l)

        mean, std, Xn, Vn, _ = global_symmetric_standardize(tx, vx, [])
        norm = lambda a: np.clip((a - mean) / std, -8.0, 8.0).astype(np.float32)

        members = []
        for si in range(n_seeds):
            m, temp = nv5.train_single_nexus_v5(
                Xn, tsq, ty, tv,
                Vn, vsq, vy, vv,
                sign_mask=GLOBAL_SIGN_MASK,
                engram_groups=GLOBAL_ENGRAM_GROUPS,
                engram_seeds=GLOBAL_ENGRAM_SEEDS,
                epochs=epochs, bs=2048, seed=500 * si + year, use_temporal=True,
            )
            members.append((m, temp))

        # Pick calibrated gate strictly on validation year Y-1 across all markets
        val_preds = []
        for _sym, xv, sqv, lrv, srv in val_slices:
            pv, _, _ = nv5.predict_ensemble_elastic(members, norm(xv), sqv, GLOBAL_SIGN_MASK, elastic_min_p)
            val_preds.append((pv, lrv, srv))
        pt, gt = pick_global_gate(val_preds, spec["step_bars"])

        # Trade unseen year Y ONCE across every market
        rs, per = [], {}
        all_un_p, all_un_y = [], []
        for sym, xu, squ, yu, lru, sru in un_slices:
            pu, _, _ = nv5.predict_ensemble_elastic(members, norm(xu), squ, GLOBAL_SIGN_MASK, elastic_min_p)
            r_sym = trade_series(pu, lru, sru, pt, gt, spec["step_bars"])
            rs.extend(r_sym)
            per[sym] = round(sum(r_sym), 1)
            all_un_p.append(pu); all_un_y.append(yu)

        r = np.array(rs, dtype=np.float64)
        gw = float(r[r > 0].sum()) if len(r) else 0.0
        gl = float(-r[r <= 0].sum()) if len(r) else 0.0
        pf = gw / gl if gl > 1e-9 else (9.99 if gw > 0 else 0.0)
        fold = dict(
            label=str(year), calls=len(r), net_r=round(float(r.sum()), 2),
            pf=round(pf, 3), gross_win=round(gw, 3), gross_loss=round(gl, 3),
            by_market=per,
        )
        folds.append(fold)
        print(
            f"  {year}: {fold['calls']:>5}t {fold['net_r']:>+8.1f}R PF={fold['pf']:.3f} "
            f"(gate={pt:.2f}/{gt:.2f}, {time.time()-t0_yr:.1f}s) {per}",
            flush=True,
        )

        # Keep latest fold for export
        un_P = np.clip(np.concatenate(all_un_p), 1e-6, 1.0)
        un_Y = np.concatenate(all_un_y)
        un_ll = float(-np.mean(np.log(un_P[np.arange(len(un_Y)), un_Y])))
        cnts = np.bincount(un_Y, minlength=3).astype(np.float64)
        base_p = np.clip(cnts / cnts.sum(), 1e-6, 1.0)
        base_ll = float(-np.mean(np.log(base_p[un_Y])))
        last_export = dict(
            members=members, mean=mean, std=std, pt=pt, gt=gt,
            samples=len(tx), holdout=len(un_Y), un_ll=un_ll, base_ll=base_ll,
        )

    summary = nv5.summarize_folds(folds)
    print(f"\n==> GLOBAL `{profile}.json` WALK-FORWARD ({first_year}-{last_year}): "
          f"{summary['calls']}t {summary['net_r']:+.1f}R PF={summary['pf']:.3f} yrs={summary['years_up']} "
          f"[{'PASS' if summary['pass_'] else 'FAIL'} — {summary['reason']}]", flush=True)

    # Export TradeModel JSON with `nexus` + `walk_forward.folds` + `gate_prob`/`gate_gap`
    eb = last_export
    primary_m, primary_t = eb["members"][0]
    extras = [
        m.export_rust_dict(GLOBAL_SIGN_MASK, elastic_min_p, 0.0, t)
        for (m, t) in eb["members"][1:]
    ]
    nexus_dict = primary_m.export_rust_dict(
        GLOBAL_SIGN_MASK, elastic_min_p, 0.0, primary_t, extra_members=extras
    )
    keep_keys = ("label", "calls", "net_r", "pf", "gross_win", "gross_loss")
    model_json = {
        "mean": [round(float(v), 6) for v in eb["mean"]],
        "std": [round(float(v), 6) for v in eb["std"]],
        "weights": nexus_dict["w_skip"],
        "bias": nexus_dict["b_skip"],
        "w1": [], "b1": [], "w2": [], "b2": [], "w3": [], "b3": [],
        "profile": f"nexus_v5_{profile}",
        "symbols": sorted(data.keys()),
        "device": "cpu_nexus_v5",
        "feature_version": 3,
        "holdout_pf": summary["pf"],
        "holdout_calls": summary["calls"],
        "holdout_net_r": summary["net_r"],
        "samples": eb["samples"],
        "holdout": eb["holdout"],
        "holdout_logloss": round(eb["un_ll"], 4),
        "baseline_logloss": round(eb["base_ll"], 4),
        "walk_forward": {"folds": [{k: f[k] for k in keep_keys} for f in folds]},
        "nexus": nexus_dict,
        "gate_prob": eb["pt"],
        "gate_gap": eb["gt"],
    }
    out_dir.mkdir(parents=True, exist_ok=True)
    out_path = out_dir / f"{profile}.json"
    out_path.write_text(json.dumps(model_json))
    print(f"Exported {out_path} ({out_path.stat().st_size / 1024:.1f} KB)", flush=True)
    return dict(profile=profile, summary=summary, folds=folds)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--profiles", nargs="+", default=["swing", "scalp"])
    ap.add_argument("--symbols", nargs="+", default=nv5.ALL_14_MARKETS)
    ap.add_argument("--first-year", type=int, default=2021)
    ap.add_argument("--seeds", type=int, default=3)
    ap.add_argument("--epochs", type=int, default=14)
    ap.add_argument("--out-dir", type=Path, default=ROOT / "data" / "models")
    ap.add_argument("--report", type=Path, default=ROOT / "build" / "nexus_v5_global_report.json")
    args = ap.parse_args()

    res = {}
    for prof in args.profiles:
        res[prof] = run_profile(prof, args.symbols, args.first_year, args.seeds, args.epochs, args.out_dir)
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps(res, indent=2))
    print(f"Saved global report -> {args.report}")


if __name__ == "__main__":
    main()
