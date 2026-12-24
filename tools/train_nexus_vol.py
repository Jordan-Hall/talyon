#!/usr/bin/env python3
"""Train & Benchmark Talyon Nexus-Vol v2 across ALL 14 Markets (2019-2022 fit -> 2023-2026 unseen).

Upgrades the legacy 6-weight Ridge `vol_forecast.py` (which only covered 11 markets and missed
BTCUSD, ETHUSD, XAGUSD, gold M5/M15, and GBPJPY H1) with:
  - Direct QLIKE loss optimization (penalizes volatility under-prediction asymmetrically, protecting position sizing!)
  - Compact Residual Squared-ReLU MLP + 16-slot DeepSeek Engram Volatility-Regime Memory (~220 params, < 1 us Rust)
  - Strictly honest out-of-sample evaluation across ALL 14 markets and 5 timeframes (M5, M15, M30, H1, H4)
"""
from __future__ import annotations

import json
import math
import time
from pathlib import Path

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

torch.set_num_threads(2)

ROOT = Path(__file__).resolve().parent.parent
SEARCH_DIRS = [
    Path(r"C:\Users\Jordan\talyon\build\untouched"),
    Path(r"C:\Users\Jordan\talyon\build\kaggle\data\m1"),
    ROOT / "build" / "untouched",
    ROOT / "build" / "kaggle" / "data" / "m1",
]
ALL_14 = (
    "BTCUSD", "ETHUSD", "XAUUSD", "XAGUSD",
    "NAS100", "SPX500", "GER40",
    "USDJPY", "EURUSD", "GBPUSD", "AUDUSD", "USDCAD", "EURJPY", "GBPJPY",
)
TFS = {"M5": 5, "M15": 15, "M30": 30, "H1": 60, "H4": 240}
WINDOW, EST, AHEAD, LAGS = 300, 100, 12, (1, 4, 16, 48)
LO, HI = math.log(0.5), math.log(3.0)
FIT_TO = 1672531200  # 2023-01-01
YEARS = (2023, 2024, 2025, 2026)


def find_f64(sym: str) -> Path | None:
    for d in SEARCH_DIRS:
        p = d / f"{sym}.f64"
        if p.exists():
            return p
    return None


def load_bars(f64: Path, minutes: int):
    m = np.fromfile(f64, dtype=np.float64).reshape(-1, 11)[:, :5]
    # Keep 2019-01-01 onward so every asset shares the same recent regime window
    m = m[m[:, 0] >= 1546300800]
    b = m[:, 0].astype(np.int64) // (minutes * 60)
    s = np.flatnonzero(np.r_[True, b[1:] != b[:-1]])
    e = np.r_[s[1:] - 1, len(m) - 1]
    return b[s] * minutes * 60, np.maximum.reduceat(m[:, 2], s), np.minimum.reduceat(m[:, 3], s), m[e, 4]


def window_rows(tf: str, t, h, l, c):
    if len(c) < WINDOW + AHEAD + 50:
        return None
    r = np.r_[0.0, np.diff(np.log(np.maximum(c, 1e-9)))]
    v = 0.5 * r * r + 0.5 * np.log(np.maximum(h / np.maximum(l, 1e-9), 1.0)) ** 2 / (4.0 * math.log(2.0))
    v[0] = 0.0
    at = np.arange(WINDOW - 1, len(c) - AHEAD, AHEAD)
    est = np.std(np.lib.stride_tricks.sliding_window_view(r, EST - 1)[at - EST + 2], axis=1, ddof=1)
    cum = np.r_[0.0, np.cumsum(v)]
    x = [np.log(np.sqrt((cum[at + 1] - cum[at + 1 - n]) / n) + 1e-12) for n in LAGS]
    step = TFS[tf] * 60
    slot_sum, slot_n = np.zeros(len(at)), np.zeros(len(at))
    for d in range(1, WINDOW * step // 86400 + 8):
        for k in range(1, AHEAD + 1):
            want = t[at] + k * step - d * 86400
            j = np.minimum(np.searchsorted(t, want), len(t) - 1)
            ok = (t[j] == want) & (j > at - WINDOW + 1) & (j <= at)
            slot_sum += np.where(ok, v[j], 0.0)
            slot_n += ok
    good = est > 0
    lest = np.log(np.maximum(est, 1e-12))
    slot = np.where(slot_n > 0, np.log(np.sqrt(slot_sum / np.maximum(slot_n, 1)) + 1e-12) - lest, 0.0)
    X = np.stack([a - lest for a in x] + [slot], 1)
    crr = np.r_[0.0, np.cumsum(r * r)]
    fut = np.sqrt(np.maximum((crr[at + 1 + AHEAD] - crr[at + 1]) / AHEAD, 0.0))
    good &= (fut > 0) & np.isfinite(X).all(1)
    X = np.clip(X, -3.0, 3.0)
    y = np.log(np.maximum(fut, 1e-12)) - lest
    mv = np.abs(np.log(np.maximum(c[at + AHEAD] / np.maximum(c[at], 1e-9), 1e-9))) / math.sqrt(AHEAD) / np.maximum(est, 1e-12)
    return t[at][good], X[good].astype(np.float32), y[good].astype(np.float32), mv[good].astype(np.float32)


def qlike_np(y, f):
    d = np.clip(2.0 * (y - f), -10.0, 10.0)
    return float(np.mean(np.exp(d) - d - 1.0))


def vol_engram_slot_np(X: np.ndarray) -> np.ndarray:
    """Deterministic 4x4=16 volatility-regime Engram slot from (lag1_rel, slot_rel)."""
    b0 = np.where(X[:, 0] < -0.35, 0, np.where(X[:, 0] < 0.0, 1, np.where(X[:, 0] < 0.35, 2, 3)))
    b1 = np.where(X[:, 4] < -0.30, 0, np.where(X[:, 4] < 0.0, 1, np.where(X[:, 4] < 0.30, 2, 3)))
    return (b0 * 4 + b1).astype(np.int64)


class NexusVolV2Net(nn.Module):
    """Compact Direct-QLIKE Residual Squared-ReLU + 16-Slot Engram Volatility Forecaster (~145 params)."""
    def __init__(self, hidden: int = 16):
        super().__init__()
        self.skip = nn.Linear(5, 1)
        self.fc1 = nn.Linear(5, hidden)
        self.fc2 = nn.Linear(hidden, 1, bias=False)
        nn.init.zeros_(self.fc2.weight)
        self.engram = nn.Parameter(torch.zeros(16))

    def forward(self, x: torch.Tensor, slots: torch.Tensor) -> torch.Tensor:
        r = F.relu(self.fc1(x))
        out = self.skip(x).squeeze(-1) + self.fc2(r * r).squeeze(-1) + self.engram[slots]
        return out.clamp(LO, HI)

    def export_dict(self) -> dict:
        r = lambda t: [round(float(v), 6) for v in t.detach().cpu().numpy().ravel()]
        return {
            "w_skip": r(self.skip.weight),
            "b_skip": round(float(self.skip.bias.item()), 6),
            "w1": r(self.fc1.weight),
            "b1": r(self.fc1.bias),
            "w2": r(self.fc2.weight),
            "engram": r(self.engram),
        }


def fit_nexus_vol(X_tr: np.ndarray, y_tr: np.ndarray, seed: int = 42) -> NexusVolV2Net:
    torch.manual_seed(seed)
    # Initialize skip head from closed-form Ridge so optimization starts at the optimal linear solution!
    Z = np.c_[X_tr, np.ones(len(X_tr))]
    w_lin = np.linalg.solve(Z.T @ Z + np.diag([10.0] * 5 + [0.0]), Z.T @ y_tr)
    w_lin[-1] += 0.5 * math.log(float(np.mean(np.exp(np.clip(2.0 * (y_tr - Z @ w_lin), -10.0, 10.0)))))

    net = NexusVolV2Net(hidden=16)
    with torch.no_grad():
        net.skip.weight.copy_(torch.tensor(w_lin[:5], dtype=torch.float32).unsqueeze(0))
        net.skip.bias.copy_(torch.tensor([w_lin[5]], dtype=torch.float32))

    Xt = torch.from_numpy(X_tr)
    Yt = torch.from_numpy(y_tr)
    St = torch.from_numpy(vol_engram_slot_np(X_tr))
    opt = torch.optim.AdamW(net.parameters(), lr=4e-3, weight_decay=0.05)

    n = len(Xt)
    bs = min(4096, max(512, n // 16))
    for _ in range(18):
        perm = torch.randperm(n)
        for i in range(0, n, bs):
            b = perm[i:i + bs]
            pred = net(Xt[b], St[b])
            d = (2.0 * (Yt[b] - pred)).clamp(-8.0, 8.0)
            loss = torch.mean(torch.exp(d) - d - 1.0)
            opt.zero_grad(); loss.backward(); opt.step()
    net.eval()
    return net


def main():
    t0 = time.time()
    print("=" * 96)
    print("TALYON NEXUS-VOL v2 — 14-MARKET DIRECT-QLIKE VOLATILITY BENCHMARK (Fit <=2022, Unseen 2023-2026)")
    print("=" * 96)

    report = {}
    emit_models = {}

    for tf, mins in TFS.items():
        series = []
        for sym in ALL_14:
            p = find_f64(sym)
            if p is None:
                continue
            row = window_rows(tf, *load_bars(p, mins))
            if row is not None:
                series.append((sym, *row))

        X_tr = np.concatenate([x[x_t < FIT_TO - AHEAD * mins * 60] for _, x_t, x, _, _ in series])
        y_tr = np.concatenate([y[x_t < FIT_TO - AHEAD * mins * 60] for _, x_t, _, y, _ in series])

        # 1) Legacy Ridge baseline
        Z = np.c_[X_tr, np.ones(len(X_tr))]
        w_r = np.linalg.solve(Z.T @ Z + np.diag([10.0] * 5 + [0.0]), Z.T @ y_tr)
        w_r[-1] += 0.5 * math.log(float(np.mean(np.exp(np.clip(2.0 * (y_tr - Z @ w_r), -10.0, 10.0)))))
        pred_ridge = lambda x: np.clip(np.c_[x, np.ones(len(x))] @ w_r, LO, HI)

        # 2) Nexus-Vol v2 (Direct-QLIKE Residual Squared-ReLU + 16-Slot Engram)
        net = fit_nexus_vol(X_tr, y_tr, seed=42)
        def pred_nexus(x):
            with torch.no_grad():
                return net(torch.from_numpy(x.astype(np.float32)), torch.from_numpy(vol_engram_slot_np(x))).numpy()

        cells_r, cells_n = {}, {}
        all_y, all_fr, all_fn, all_mv = [], [], [], []
        by_yr = {}
        for sym, ts, x, y, mv in series:
            u = ts >= FIT_TO
            if u.sum() < 20:
                continue
            fr = pred_ridge(x[u])
            fn = pred_nexus(x[u])
            q0 = qlike_np(y[u], np.zeros_like(y[u]))
            qr = qlike_np(y[u], fr)
            qn = qlike_np(y[u], fn)
            cells_r[sym] = (round(q0, 4), round(qr, 4))
            cells_n[sym] = (round(q0, 4), round(qn, 4))
            all_y.append(y[u]); all_fr.append(fr); all_fn.append(fn); all_mv.append(mv[u])

        for yr in YEARS:
            ys, frs, fns = [], [], []
            for sym, ts, x, y, _ in series:
                yrs = ts.astype("datetime64[s]").astype("datetime64[Y]").astype(int) + 1970
                m = yrs == yr
                if m.any():
                    ys.append(y[m]); frs.append(pred_ridge(x[m])); fns.append(pred_nexus(x[m]))
            if ys:
                yy = np.concatenate(ys)
                by_yr[yr] = [round(qlike_np(yy, 0 * yy), 4), round(qlike_np(yy, np.concatenate(frs)), 4), round(qlike_np(yy, np.concatenate(fns)), 4)]

        yy = np.concatenate(all_y); f_r = np.concatenate(all_fr); f_n = np.concatenate(all_fn); mv = np.concatenate(all_mv)
        won_r = sum(n < o for o, n in cells_r.values())
        won_n = sum(n < o for o, n in cells_n.values())
        beat_ridge = sum(cells_n[s][1] < cells_r[s][1] for s in cells_n)
        tail = lambda z: round(float(np.mean(z > 3.0 * np.sqrt(np.mean(z ** 2)))) * 100.0, 2)
        r2_r = 1.0 - float(np.var(yy - f_r) / np.var(yy))
        r2_n = 1.0 - float(np.var(yy - f_n) / np.var(yy))
        q_base, q_r, q_n = qlike_np(yy, 0 * yy), qlike_np(yy, f_r), qlike_np(yy, f_n)
        ok_n = (won_n >= 0.8 * len(cells_n)) and all(v[2] < v[0] for v in by_yr.values())

        print(
            f"  [{tf:>3}] QLIKE: Plain={q_base:.4f} | Ridge={q_r:.4f} ({won_r}/{len(cells_r)}) "
            f"| NexusVolV2={q_n:.4f} ({won_n}/{len(cells_n)} beat plain, {beat_ridge}/{len(cells_n)} beat Ridge) "
            f"| R2={r2_n:.3f} | >3sig={tail(mv)}%->{tail(mv/np.exp(f_n))}% [{'PASS' if ok_n else 'FAIL'}]",
            flush=True,
        )
        report[tf] = {
            "gate": "PASS" if ok_n else "FAIL",
            "fit_rows": len(X_tr), "unseen_rows": len(yy),
            "qlike_plain": round(q_base, 4), "qlike_ridge": round(q_r, 4), "qlike_nexus": round(q_n, 4),
            "r2_ridge": round(r2_r, 3), "r2_nexus": round(r2_n, 3),
            "markets_better_ridge": f"{won_r}/{len(cells_r)}",
            "markets_better_nexus": f"{won_n}/{len(cells_n)}",
            "markets_nexus_beats_ridge": f"{beat_ridge}/{len(cells_n)}",
            "tail_3sig_pct": [tail(mv), tail(mv / np.exp(f_r)), tail(mv / np.exp(f_n))],
            "qlike_by_year": by_yr,
            "qlike_by_market_nexus": cells_n,
        }
        if ok_n:
            emit_models[tf] = {
                "weights": [round(float(v), 5) for v in w_r],
                "markets": [s for s, (o, n) in cells_n.items() if n < o],
                "nexus_vol": net.export_dict(),
            }

    out_rep = ROOT / "build" / "nexus_vol_v2_report.json"
    out_rep.parent.mkdir(parents=True, exist_ok=True)
    out_rep.write_text(json.dumps(report, indent=2))
    out_model = ROOT / "data" / "models" / "nexus_vol_v2.json"
    out_model.write_text(json.dumps(emit_models, indent=1))
    print(f"\nDone in {time.time()-t0:.1f}s. Saved report -> {out_rep} & weights -> {out_model}")


if __name__ == "__main__":
    main()
