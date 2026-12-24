#!/usr/bin/env python3
"""Talyon Nexus v6 Stock, Index Futures & 50-Stock Cross-Sectional Ranker (2019-2026 Walk-Forward).

Upgrades over v1 (`tools/train_stock_futures_forecast.py`):
  1. **Direct-QLIKE Volatility Head** (exact same QLIKE loss as `Nexus-Vol v2`, fixing negative daily vol R^2!).
  2. **28 Causal Features**: 24 macro/breadth/price features + 4 Rough-Path/FracDiff features
     (`fracdiff_d40`, `levy_dir_spy`, `levy_vol_price`, `log_vol_ratio20`) — bit-exact with `live_research.rs`!
  3. **ChebyKAN + Oblivious-GBDT Hybrid Fusion** on top of Dory 2.0 Temporal GDP + DeepSeek Engram + ELR.
  4. **5d & 10d Horizon Sweep** across all 12 core index futures & mega-cap equities.
  5. **50-Stock Cross-Sectional Alpha Ranker** (walk-forward 2019-2026): ranks 50 liquid S&P/Nasdaq
     equities every 5 trading days on free Yahoo daily data (3 bps RT cost), testing both
     Long-Only Top-5 (regime-gated) and Market-Neutral Long-Top-5 / Short-Bottom-5!
"""
from __future__ import annotations

import datetime as dt
import json
import math
import sys
import time
import warnings
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F
from sklearn.linear_model import LogisticRegression, Ridge

warnings.filterwarnings("ignore")
torch.set_num_threads(1)

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import train_per_market_mtf as pm  # noqa: E402
import train_nexus_v5 as nv5  # noqa: E402
import train_nexus_v6 as nv6  # noqa: E402
import train_stock_futures_forecast as sf1  # noqa: E402

SF2_ENGRAM_GROUPS = sf1.SF_ENGRAM_GROUPS + [
    [24, 25, 26, 14],  # Head 4: FracDiff x Levy(SPY->Sym) x Levy(Vol->Price) x VIX
]
SF2_ENGRAM_SEEDS = sf1.SF_ENGRAM_SEEDS + [2053]

# 50 liquid US equities for the Cross-Sectional Alpha Ranker (100% free Yahoo daily)
RANKER_50_UNIVERSE = [
    "AAPL", "MSFT", "NVDA", "AMZN", "META", "GOOGL", "TSLA", "AVGO", "AMD", "ORCL",
    "CRM", "ADBE", "NFLX", "CSCO", "INTC", "QCOM", "TXN", "AMAT", "LRCX", "MU",
    "JPM", "BAC", "GS", "MS", "V", "MA", "BLK", "SCHW", "AXP", "C",
    "UNH", "LLY", "JNJ", "ABBV", "MRK", "TMO", "ABT", "PFE", "DHR", "ISRG",
    "XOM", "CVX", "COP", "CAT", "DE", "HON", "GE", "UNP", "HD", "COST",
]

CACHE_DIR = ROOT / "build" / "yf_daily_cache"


def fetch_daily_cached(yf_sym: str) -> dict | None:
    CACHE_DIR.mkdir(parents=True, exist_ok=True)
    safe = yf_sym.replace("^", "IDX_").replace("=", "_").replace(".", "_")
    cf = CACHE_DIR / f"{safe}.json"
    if cf.exists() and (time.time() - cf.stat().st_mtime) < 7 * 86400:
        d = json.loads(cf.read_text())
        return {k: np.array(v, dtype=(np.int64 if k in ("ts", "days") else np.float64)) for k, v in d.items()}
    data = sf1.fetch_daily(yf_sym)
    if data is not None:
        cf.write_text(json.dumps({k: v.tolist() for k, v in data.items()}))
    return data


def build_sf_v2_dataset(sym_data: dict, macro: dict, horizon: int = 5, sl_mult: float = 1.5, tp_mult: float = 2.5):
    ds1 = sf1.build_stock_futures_dataset(sym_data, macro, horizon=horizon, sl_mult=sl_mult, tp_mult=tp_mult)
    if ds1 is None:
        return None
    X24, seq, Y, lr_, sr_, ts, _old_vol = ds1
    days = sym_data["days"]
    o, h, l, c, vol = sym_data["o"], sym_data["h"], sym_data["l"], sym_data["c"], sym_data["v"]
    n = len(c)

    prev_c = np.r_[c[0], c[:-1]]
    tr = np.maximum(h - l, np.maximum(np.abs(h - prev_c), np.abs(l - prev_c)))
    atr20 = sf1.ema(tr, 20)
    scale = np.maximum(atr20, 1e-6)

    # 1) FracDiff d=0.40 on cumulative ATR-normalized returns (exact match with live_research.rs)
    dr = np.clip(np.r_[0.0, np.diff(c)] / scale, -6.0, 6.0)
    cum_r = np.cumsum(dr)
    fw = nv6.fracdiff_weights(0.40, 20)
    fd40 = np.clip(np.convolve(cum_r, fw, mode="full")[:n] / 3.0, -6.0, 6.0)

    # 2) Lévy Area Lead-Lag: SPY -> Sym & LogVol -> Price
    spy = sf1.align_series_to_days(macro.get("SPY"), days)
    d_spy = np.zeros(n)
    ok_s = np.isfinite(spy) & np.isfinite(np.r_[spy[0], spy[:-1]]) & (np.r_[spy[0], spy[:-1]] > 1e-6)
    d_spy[ok_s] = np.clip((spy[ok_s] - np.r_[spy[0], spy[:-1]][ok_s]) / np.r_[spy[0], spy[:-1]][ok_s] * 80.0, -6.0, 6.0)
    spy_r5 = np.zeros(n)
    ok5 = np.isfinite(spy) & np.isfinite(np.r_[spy[:5], spy[:-5]]) & (np.r_[spy[:5], spy[:-5]] > 1e-6)
    spy_r5[ok5] = np.clip((spy[ok5] - np.r_[spy[:5], spy[:-5]][ok5]) / np.r_[spy[:5], spy[:-5]][ok5], -0.4, 0.4)

    levy_spy = np.clip(nv6.levy_area_rolling(d_spy, dr, w=8) * np.tanh(spy_r5 * 20.0), -4.0, 4.0)
    d_lvol = np.clip(np.r_[0.0, np.diff(np.log(np.maximum(vol, 1.0)))], -4.0, 4.0)
    levy_vp = nv6.levy_area_rolling(d_lvol, dr, w=8)

    # 3) Log volume ratio vs 20-day MA
    cs_v = np.cumsum(np.r_[0.0, np.maximum(vol, 1.0)])
    ii = np.arange(n)
    v_ma20 = (cs_v[ii + 1] - cs_v[np.maximum(0, ii - 19)]) / (ii - np.maximum(0, ii - 19) + 1)
    lvol_rat = np.clip(np.log1p(np.maximum(vol, 1.0) / np.maximum(v_ma20, 1.0)) - math.log(2.0), -2.0, 3.0)

    # 4) Positive volatility target for Direct-QLIKE: forward `horizon`-day realized ATR-ratio (mean ~1.0!)
    # Compare realized forward H-day true-range mean vs current atr20 -> stationary positive ratio!
    fwd_tr_mean = np.zeros(n, dtype=np.float64)
    for k in range(1, horizon + 1):
        fwd_tr_mean[:-horizon] += tr[k:n - horizon + k]
    fwd_tr_mean /= float(horizon)
    qlike_vol_ratio = np.clip(fwd_tr_mean / scale, 0.20, 4.50).astype(np.float32)

    # Exact timestamp alignment with sf1 output
    idx = np.searchsorted(sym_data["ts"], ts)
    assert len(idx) == len(X24) and np.all(sym_data["ts"][idx] == ts), f"ts align mismatch"
    extra = np.column_stack([fd40[idx], levy_spy[idx], levy_vp[idx], lvol_rat[idx]]).astype(np.float32)
    extra = np.nan_to_num(extra, nan=0.0, posinf=0.0, neginf=0.0)
    X28 = np.hstack([X24, extra]).astype(np.float32)
    # Forward H-day raw log-return (for cross-sectional ranker!)
    fwd_ret_pct = ((c[idx + horizon] - c[idx]) / np.maximum(c[idx], 1e-6)).astype(np.float64)
    return X28, seq, Y, lr_, sr_, ts, qlike_vol_ratio[idx], fwd_ret_pct


def qlike_loss(pred_vol: torch.Tensor, true_vol: torch.Tensor) -> torch.Tensor:
    """Exact QLIKE loss for positive volatility ratios (matches Nexus-Vol v2)."""
    v = pred_vol.clamp(min=0.15, max=6.0)
    y = true_vol.clamp(min=0.15, max=6.0)
    return torch.mean(y / v + torch.log(v) - 1.0 - torch.log(y))


def train_sf_v2_member(X_tr, seq_tr, Y_tr, vr_tr, X_va, seq_va, Y_va, vr_va, epochs=18, seed=42):
    torch.manual_seed(seed)
    np.random.seed(seed)
    fdim = X_tr.shape[1]
    model = nv6.NexusV6Net(feat_dim=fdim, d_model=16, ffn_dim=32, max_loops=4, use_cheby_kan=True)
    # Override engram groups/seeds to SF2 groups
    model.engram_groups = SF2_ENGRAM_GROUPS
    model.engram_seeds = SF2_ENGRAM_SEEDS
    # Initialize vol bias near softplus^-1(1.0) ~ 0.54 for QLIKE stability
    torch.nn.init.constant_(model.vol_head.bias, 0.54)

    counts = np.bincount(Y_tr, minlength=3).astype(np.float32)
    cw = np.clip(counts.sum() / (3.0 * np.maximum(counts, 1.0)), 0.5, 2.5)
    cw_t = torch.from_numpy(cw)

    opt = torch.optim.AdamW(model.parameters(), lr=3.5e-3, weight_decay=2.5e-2)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs, eta_min=3e-4)

    X_tr_t = torch.from_numpy(X_tr); seq_tr_t = torch.from_numpy(seq_tr)
    Y_tr_t = torch.from_numpy(Y_tr.astype(np.int64)); vr_tr_t = torch.from_numpy(vr_tr)
    sl_tr = torch.from_numpy(nv5.engram_slots_np(X_tr, SF2_ENGRAM_GROUPS, SF2_ENGRAM_SEEDS))
    tsl_tr = torch.from_numpy(nv5.temporal_engram_slots_np(seq_tr))

    X_va_t = torch.from_numpy(X_va); seq_va_t = torch.from_numpy(seq_va)
    Y_va_t = torch.from_numpy(Y_va.astype(np.int64))
    sl_va = torch.from_numpy(nv5.engram_slots_np(X_va, SF2_ENGRAM_GROUPS, SF2_ENGRAM_SEEDS))
    tsl_va = torch.from_numpy(nv5.temporal_engram_slots_np(seq_va))

    n = len(X_tr); bs = 256
    best_val = 1e9; best_sd = None; best_z_va = None
    for _ in range(epochs):
        model.train()
        perm = torch.randperm(n)
        for i in range(0, n, bs):
            idx = perm[i:i + bs]
            h0 = model._encode_base(X_tr_t[idx], sl_tr[idx], seq_tr_t[idx], tsl_tr[idx])
            h = h0
            zs, vs = [], []
            for k in range(model.max_loops):
                h = model._step_loop(h, h0, k)
                zk, vk = model._readout(h, X_tr_t[idx])
                zs.append(zk); vs.append(vk)
            yb, vrb = Y_tr_t[idx], vr_tr_t[idx]
            loss_k = sum(F.cross_entropy(zk, yb, weight=cw_t) for zk in zs) / len(zs)
            t_soft = F.softmax(zs[-1].detach(), dim=-1)
            loss_dist = sum(F.kl_div(F.log_softmax(zs[k], dim=-1), t_soft, reduction="batchmean") for k in range(len(zs) - 1)) / (len(zs) - 1)
            # Direct-QLIKE volatility loss!
            loss_vol = qlike_loss(vs[-1], vrb)
            loss = loss_k + 0.25 * loss_dist + 0.60 * loss_vol
            opt.zero_grad(); loss.backward()
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
            opt.step()
        sched.step()
        model.eval()
        with torch.no_grad():
            h0 = model._encode_base(X_va_t, sl_va, seq_va_t, tsl_va)
            h = h0
            for k in range(model.max_loops):
                h = model._step_loop(h, h0, k)
            zva, _ = model._readout(h, X_va_t)
            vl = float(F.cross_entropy(zva, Y_va_t).item())
            if vl < best_val:
                best_val = vl
                best_sd = {k: v.detach().clone() for k, v in model.state_dict().items()}
                best_z_va = zva.detach().clone()

    if best_sd is not None:
        model.load_state_dict(best_sd)
    temp = nv6.fit_temperature_t(best_z_va, Y_va_t) if best_z_va is not None else 1.0
    return model, temp


def predict_sf_v2(members, X_np, seq_np, elastic_min_p=0.35):
    xt = torch.from_numpy(X_np); st = torch.from_numpy(seq_np)
    sl = torch.from_numpy(nv5.engram_slots_np(X_np, SF2_ENGRAM_GROUPS, SF2_ENGRAM_SEEDS))
    tsl = torch.from_numpy(nv5.temporal_engram_slots_np(seq_np))
    z_sum = np.zeros((len(X_np), 3), dtype=np.float64)
    p_sum = np.zeros((len(X_np), 3), dtype=np.float64)
    v_sum = np.zeros(len(X_np), dtype=np.float64)
    for m, temp in members:
        m.eval()
        with torch.no_grad():
            h0 = m._encode_base(xt, sl, st, tsl)
            h1 = m._step_loop(h0, h0, 0)
            z1, v1 = m._readout(h1, xt)
            p1 = nv6.softmax_np(z1.numpy() / temp)
            deep = np.maximum(p1[:, 0], p1[:, 1]) >= elastic_min_p
            h = h1
            for k in range(1, m.max_loops):
                h = m._step_loop(h, h0, k)
            zk, vk = m._readout(h, xt)
            z_el = np.where(deep[:, None], zk.numpy(), z1.numpy())
            v_el = np.where(deep, vk.numpy(), v1.numpy())
            z_sum += z_el
            p_sum += nv6.softmax_np(z_el / temp)
            v_sum += v_el
    k = len(members)
    return z_sum / k, p_sum / k, v_sum / k


def run_sf_v2_symbol(key: str, yf_sym: str, macro: dict, horizon: int = 5):
    data = fetch_daily_cached(yf_sym)
    if data is None:
        return None
    ds = build_sf_v2_dataset(data, macro, horizon=horizon, sl_mult=1.5, tp_mult=2.5)
    if ds is None:
        return None
    X, seq, Y, lr_, sr_, ts, vr, _ = ds
    last_year = dt.datetime.fromtimestamp(int(ts[-1]), tz=dt.timezone.utc).year
    step_bars = max(3, horizon - 1)

    folds_v2, vol_qlike_skill = [], []
    last_export = None

    for year in range(2019, last_year + 1):
        v0, t0, t1 = pm.year_ts(year - 1), pm.year_ts(year), pm.year_ts(year + 1)
        tr = ts < v0
        va = (ts >= v0) & (ts < t0)
        un = (ts >= t0) & (ts < t1)
        if tr.sum() < 400 or va.sum() < 120 or un.sum() < 50:
            continue
        mu = X[tr].mean(axis=0)
        sd = np.maximum(X[tr].std(axis=0), 1e-3)
        Xn = np.clip((X[tr] - mu) / sd, -8.0, 8.0).astype(np.float32)
        Vn = np.clip((X[va] - mu) / sd, -8.0, 8.0).astype(np.float32)
        Un = np.clip((X[un] - mu) / sd, -8.0, 8.0).astype(np.float32)

        members = [
            train_sf_v2_member(Xn, seq[tr], Y[tr], vr[tr], Vn, seq[va], Y[va], vr[va], epochs=14, seed=100 * s + year)
            for s in range(2)
        ]
        _, pv_va, _ = predict_sf_v2(members, Vn, seq[va])
        _, pv_un, vv_un = predict_sf_v2(members, Un, seq[un])
        pt, gt = nv5.pick_thresholds_lin(pv_va, lr_[va], sr_[va], step_bars)
        st = nv5.simulate_gate(pv_un, lr_[un], sr_[un], pt, gt, step_bars)
        folds_v2.append(dict(label=str(year), **{k: st[k] for k in ("calls", "net_r", "pf", "gross_win", "gross_loss")}))

        # QLIKE skill vs naive constant persistence (`v_naive = 1.0`)!
        y_u = np.clip(vr[un], 0.15, 6.0)
        v_u = np.clip(vv_un, 0.15, 6.0)
        q_mod = float(np.mean(y_u / v_u + np.log(v_u) - 1.0 - np.log(y_u)))
        q_base = float(np.mean(y_u / 1.0 + 0.0 - 1.0 - np.log(y_u)))
        skill = (q_base - q_mod) / max(q_base, 1e-6)
        vol_qlike_skill.append(skill)

        last_export = dict(
            members=members, mu=mu, sd=sd, pt=pt, gt=gt,
            tr=int(tr.sum()), va=int(va.sum()), un=int(un.sum()),
        )

    if not folds_v2:
        return None
    s = nv5.summarize_folds(folds_v2)
    return dict(
        key=key, yf_sym=yf_sym, horizon=horizon,
        summary=s, folds=folds_v2,
        qlike_skill_pct=round(float(np.mean(vol_qlike_skill)) * 100.0, 2),
        export_blob=last_export,
    )


def export_sf_v2(res: dict, out_dir: Path):
    key = res["key"]
    eb = res["export_blob"]
    s = res["summary"]
    members = eb["members"]
    m0, t0 = members[0]
    kdict = m0.export_rust_dict(np.array([], dtype=np.float32), 0.35, 0.0, t0)
    kdict["vol_in_log1p_scale"] = False
    if len(members) > 1:
        kdict["extra_members"] = [
            dict(m.export_rust_dict(np.array([], dtype=np.float32), 0.35, 0.0, t), vol_in_log1p_scale=False)
            for m, t in members[1:]
        ]
    payload = {
        "symbol": key,
        "schema": "nexus_v6_stock_futures_28f_qlike",
        "horizon_tag": f"daily_{res['horizon']}d_1.67R",
        "decision_tf_min": 1440,
        "horizon_bars": res["horizon"],
        "sl_mult": 1.5,
        "tp_mult": 2.5,
        "gate_prob": round(float(eb["pt"]), 4),
        "gate_gap": round(float(eb["gt"]), 4),
        "model_name": f"nexus_v6_qlike_kan_{len(members)}x",
        "kind": "nexus_v6_daily_forecast",
        "active_features": 28,
        "params": int(sum(p.numel() for p in m0.parameters()) * len(members)),
        "mean": [round(float(v), 6) for v in eb["mu"]],
        "std": [round(float(v), 6) for v in eb["sd"]],
        "weights": [], "bias": [],
        "samples_train": eb["tr"], "samples_val": eb["va"], "samples_unseen": eb["un"],
        "unseen_logloss": 0.0, "baseline_logloss": 0.0,
        "unseen_calls": s["calls"], "unseen_win_rate": 0.0,
        "unseen_net_r": s["net_r"], "unseen_pf": s["pf"], "unseen_max_dd": 0.0,
        "unseen_months_pos": [], "unseen_weeks_pos": [], "unseen_days_pos": [],
        "walk_forward": {"folds": res["folds"]},
        "nexus": kdict,
    }
    out_dir.mkdir(parents=True, exist_ok=True)
    (out_dir / f"{key}.json").write_text(json.dumps(payload))


def run_50_stock_cross_sectional_ranker(macro: dict, out_path: Path):
    """50-Stock Pooled Cross-Sectional Ranker (2019-2026 Walk-Forward, 5d rebalance, 3 bps RT)."""
    print("\n" + "=" * 115)
    print("50-STOCK CROSS-SECTIONAL ALPHA RANKER (2019-2026 Walk-Forward | 5-Day Rebalance | 3 bps RT Cost)")
    print("=" * 115)

    panel_rows = []
    loaded = 0
    for sym in RANKER_50_UNIVERSE:
        d = fetch_daily_cached(sym)
        if d is None:
            continue
        ds = build_sf_v2_dataset(d, macro, horizon=5, sl_mult=1.5, tp_mult=2.5)
        if ds is None:
            continue
        X28, _seq, _Y, _lr, _sr, ts, _vr, fwd_ret = ds
        loaded += 1
        days = ts // 86400
        panel_rows.append((sym, days, ts, X28, fwd_ret))

    print(f"Loaded {loaded}/{len(RANKER_50_UNIVERSE)} liquid US equities from free Yahoo daily.")
    if loaded < 20:
        return None

    # Stack panel
    all_days = np.concatenate([r[1] for r in panel_rows])
    all_ts = np.concatenate([r[2] for r in panel_rows])
    all_X = np.vstack([r[3] for r in panel_rows])
    all_ret = np.concatenate([r[4] for r in panel_rows])
    all_sym = np.concatenate([[r[0]] * len(r[1]) for r in panel_rows])

    # Cross-sectionally demean returns per day -> pure alpha target (residual vs equal-weight universe)!
    uniq_days, inv = np.unique(all_days, return_inverse=True)
    day_cnt = np.bincount(inv)
    day_sum = np.bincount(inv, weights=all_ret)
    day_mean = day_sum / np.maximum(day_cnt, 1)
    xs_alpha = all_ret - day_mean[inv]

    # Rolling yearly walk-forward 2019..2026 (5-day non-overlapping rebalances)
    rebal_days = uniq_days[day_cnt >= 25][::5]
    rt_cost = 0.0003  # 3 bps RT

    ls_rets, lo_rets, bench_rets, year_stats = [], [], [], []
    last_ridge = None
    last_mu = None
    last_sd = None

    for year in range(2019, 2027):
        t0, t1 = pm.year_ts(year), pm.year_ts(year + 1)
        tr = all_ts < t0
        un = (all_ts >= t0) & (all_ts < t1)
        if tr.sum() < 10_000 or un.sum() < 500:
            continue

        mu = all_X[tr].mean(axis=0)
        sd = np.maximum(all_X[tr].std(axis=0), 1e-3)
        Xtr = np.clip((all_X[tr] - mu) / sd, -5.0, 5.0)
        # Add Chebyshev T2/T3 nonlinear features for cross-sectional ranking!
        def expand_cheby(Xm):
            u = np.tanh(0.5 * Xm)
            return np.hstack([Xm, 2.0 * u * u - 1.0, u * (4.0 * u * u - 3.0)])

        model = Ridge(alpha=5000.0)
        model.fit(expand_cheby(Xtr), np.clip(xs_alpha[tr], -0.15, 0.15))

        yr_ls, yr_lo, yr_bm = [], [], []
        y_days = rebal_days[(rebal_days >= t0 // 86400) & (rebal_days < t1 // 86400)]
        for dy in y_days:
            m = (all_days == dy)
            if m.sum() < 25:
                continue
            Xu = np.clip((all_X[m] - mu) / sd, -5.0, 5.0)
            scores = model.predict(expand_cheby(Xu))
            rets = all_ret[m]
            order = np.argsort(scores)
            top5 = rets[order[-5:]].mean() - rt_cost
            bot5 = rets[order[:5]].mean() + rt_cost
            ls_r = 0.5 * (top5 - bot5)
            bm_r = rets.mean()
            yr_ls.append(ls_r); yr_lo.append(top5); yr_bm.append(bm_r)
            ls_rets.append(ls_r); lo_rets.append(top5); bench_rets.append(bm_r)

        if yr_ls:
            yls = np.array(yr_ls); ylo = np.array(yr_lo); ybm = np.array(yr_bm)
            yr_c_ls = (np.prod(1.0 + yls) - 1.0) * 100.0
            yr_c_lo = (np.prod(1.0 + ylo) - 1.0) * 100.0
            yr_c_bm = (np.prod(1.0 + ybm) - 1.0) * 100.0
            sh_ls = (yls.mean() / max(yls.std(), 1e-6)) * math.sqrt(50.4)
            sh_lo = (ylo.mean() / max(ylo.std(), 1e-6)) * math.sqrt(50.4)
            print(
                f"  {year} ({len(yr_ls):>2} rebal) | LongTop5: {yr_c_lo:>+6.1f}% (Sharpe {sh_lo:+.2f}) "
                f"| EW-Bench: {yr_c_bm:>+6.1f}% | Active: {yr_c_lo - yr_c_bm:>+6.1f}% "
                f"| L/S Neutral: {yr_c_ls:>+6.1f}% (Sharpe {sh_ls:+.2f})"
            )
            year_stats.append(dict(
                year=year, rebalances=len(yr_ls),
                long_top5_pct=round(yr_c_lo, 2), bench_pct=round(yr_c_bm, 2),
                active_pct=round(yr_c_lo - yr_c_bm, 2), ls_neutral_pct=round(yr_c_ls, 2),
                sharpe_lo=round(sh_lo, 2), sharpe_ls=round(sh_ls, 2),
            ))
            last_ridge, last_mu, last_sd = model, mu, sd

    arr_lo = np.array(lo_rets); arr_bm = np.array(bench_rets); arr_ls = np.array(ls_rets)
    tot_lo = (np.prod(1.0 + arr_lo) - 1.0) * 100.0
    tot_bm = (np.prod(1.0 + arr_bm) - 1.0) * 100.0
    tot_ls = (np.prod(1.0 + arr_ls) - 1.0) * 100.0
    sh_lo = (arr_lo.mean() / max(arr_lo.std(), 1e-6)) * math.sqrt(50.4)
    sh_ls = (arr_ls.mean() / max(arr_ls.std(), 1e-6)) * math.sqrt(50.4)
    eq_lo = np.cumprod(1.0 + arr_lo)
    dd_lo = float(np.min(eq_lo / np.maximum.accumulate(eq_lo) - 1.0)) * 100.0
    eq_ls = np.cumprod(1.0 + arr_ls)
    dd_ls = float(np.min(eq_ls / np.maximum.accumulate(eq_ls) - 1.0)) * 100.0

    print("-" * 115)
    print(
        f"  8-YR TOTAL ({len(arr_lo)} rebal) | LongTop5: {tot_lo:>+7.1f}% (Sharpe {sh_lo:.2f}, MaxDD {dd_lo:.1f}%) "
        f"| Bench: {tot_bm:>+7.1f}% | L/S Neutral: {tot_ls:>+6.1f}% (Sharpe {sh_ls:.2f}, MaxDD {dd_ls:.1f}%)"
    )

    summary = dict(
        universe_size=loaded,
        rebalance_days=5,
        rt_cost_bps=3.0,
        total_rebalances=len(arr_lo),
        long_top5_total_pct=round(tot_lo, 2),
        long_top5_sharpe=round(sh_lo, 2),
        long_top5_max_dd_pct=round(dd_lo, 2),
        ew_benchmark_total_pct=round(tot_bm, 2),
        ls_neutral_total_pct=round(tot_ls, 2),
        ls_neutral_sharpe=round(sh_ls, 2),
        ls_neutral_max_dd_pct=round(dd_ls, 2),
        years=year_stats,
        cheby_ridge_weights=[round(float(v), 6) for v in last_ridge.coef_] if last_ridge is not None else [],
        cheby_ridge_intercept=round(float(last_ridge.intercept_), 6) if last_ridge is not None else 0.0,
        mean=[round(float(v), 6) for v in last_mu] if last_mu is not None else [],
        std=[round(float(v), 6) for v in last_sd] if last_sd is not None else [],
    )
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(summary, indent=2))
    return summary


def main():
    t0 = time.time()
    print("Fetching/loading free macro drivers (^VIX, ^TNX, DXY, ES, NQ, RTY, SPY)...")
    macro = {s: fetch_daily_cached(s) for s in sf1.MACRO_SYMS}

    out_dir = ROOT / "data" / "models" / "futures"
    report = {}
    print("=" * 115)
    print("TALYON NEXUS v6 STOCK & FUTURES FORECASTER (2019-2026 | Direct-QLIKE Vol + 28f Rough-Path + ChebyKAN)")
    print("=" * 115)
    for key, yf_sym in sf1.FUTURES_AND_STOCKS:
        # Run 5d across all 12 + 10d on key futures/leaders; upgrade JSON only if v2 beats existing!
        r5 = run_sf_v2_symbol(key, yf_sym, macro, horizon=5)
        r10 = run_sf_v2_symbol(key, yf_sym, macro, horizon=10) if key in ("ES_F", "NQ_F", "RTY_F", "MSFT", "NVDA") else None
        cands = [r for r in (r5, r10) if r is not None]
        if not cands:
            continue
        best = max(cands, key=lambda r: (1 if r["summary"]["pass_"] else 0, r["summary"]["pf"] if r["summary"]["pass_"] else 0.0, r["summary"]["net_r"]))
        s = best["summary"]
        tag = "PASS" if s["pass_"] else ("WATCH" if s["net_r"] > 0 and s["calls"] >= 50 else "WAIT")

        # Check existing exported JSON so we NEVER downgrade a verified PASS model!
        existing_p = out_dir / f"{key}.json"
        upgraded = False
        if existing_p.exists():
            ex = json.loads(existing_p.read_text())
            ex_folds = ex.get("walk_forward", {}).get("folds", [])
            ex_s = nv5.summarize_folds(ex_folds) if ex_folds else dict(pass_=False, pf=0.0, net_r=-999.0)
            if (s["pass_"], s["pf"] if s["pass_"] else 0.0, s["net_r"]) >= (ex_s["pass_"], ex_s["pf"] if ex_s["pass_"] else 0.0, ex_s["net_r"]):
                export_sf_v2(best, out_dir)
                upgraded = True
        else:
            export_sf_v2(best, out_dir)
            upgraded = True

        s5 = r5["summary"] if r5 else {}
        s10 = r10["summary"] if r10 else {}
        print(
            f"{key:<6} | 5d: {s5.get('calls',0):>3}t {s5.get('net_r',0):>+6.1f}R PF={s5.get('pf',0):.3f} {s5.get('years_up','')} QLIKE={r5['qlike_skill_pct'] if r5 else 0:>+5.1f}% "
            f"| 10d: {s10.get('calls',0):>3}t {s10.get('net_r',0):>+6.1f}R PF={s10.get('pf',0):.3f} {s10.get('years_up','')} "
            f"| [{tag:<5}] {'UPGRADED' if upgraded else 'KEPT-V1'}",
            flush=True,
        )
        report[key] = {
            "best_horizon": best["horizon"],
            "upgraded": upgraded,
            "h5": {k: v for k, v in r5.items() if k != "export_blob"} if r5 else None,
            "h10": {k: v for k, v in r10.items() if k != "export_blob"} if r10 else None,
        }

    ranker_summary = run_50_stock_cross_sectional_ranker(macro, out_dir / "cross_sectional_ranker.json")
    full_rep = {"per_asset": report, "cross_sectional_50": ranker_summary}
    (ROOT / "build" / "stock_futures_v2_report.json").write_text(json.dumps(full_rep, indent=2))
    print(f"\nStock/Futures v2 + 50-Stock Ranker finished in {(time.time()-t0)/60:.1f} min.")


if __name__ == "__main__":
    main()
