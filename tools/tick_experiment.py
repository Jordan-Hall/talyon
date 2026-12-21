"""Pre-registered: does the raw tick stream, with no bars and no hand-made
features, say anything about the next minutes that is worth the spread?

Data: the real bid/ask tick archive (tools/import_historical_ticks.py, GDTK v1).
Only the order and size of ticks inside one day file are used, never the clock
time of day, so the archive's broker clock cannot leak in.

Decision points: every STEP_S seconds, once the day has SEQ ticks behind it.
Input (per tick, last SEQ ticks): mid change in units of the current spread
(clipped to +-8), log(1 + ms since the previous tick), spread over the day's
median spread so far. Nothing else.

Targets, for H in HORIZONS seconds: mid change over the next H seconds in units
of the spread at the decision (direction), and log of the summed |mid change|
over the next H seconds in spreads (volatility, the control).

Years (fixed before running): pretrain and train 2017-2020, pick thresholds on
2021, test 2022, 2023, 2024 and 2025 one by one. The model is never refit on a
test year.

Arms:
  L  ridge on the flattened raw sequence
  G  small GRU trained on all horizons at once (direction + volatility)
  P  GRU encoder pretrained self-supervised on 2009-2020 ticks (next-tick
     mid change and wait, the next-event objective of order-flow foundation
     models), frozen, then ridge heads; trained heads use 2017-2020 only
  V  volatility baseline: log summed |mid change| of the last SEQ ticks
     (volatility target only)

Trading: at a decision, BUY if the predicted move > k spreads, SELL if < -k,
close after H seconds at the then mid, pay one full spread (the archive's,
which is wider than a good broker's: the break-even spread is reported too).
k is the quantile of |prediction| on 2021 that made the most there.
Gate per market, arm and horizon: >= 50 test trades, net > 0, PF >= 1.10,
profit in >= 3 of 4 test years.

  python tools/tick_experiment.py --archive C:/Users/Jordan/tick-archive
"""
from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from import_historical_ticks import decode_day  # noqa: E402

SEQ = 64
STEP_S = 60
HORIZONS = (60, 300, 1800)
TRAIN_YEARS = range(2017, 2021)
PRETRAIN_YEARS = range(2009, 2021)
PICK_YEAR = 2021
TEST_YEARS = (2022, 2023, 2024, 2025)
DAYS_PER_YEAR = 30
PRETRAIN_DAYS_PER_YEAR = 15
MARKETS = ("XAUUSD", "EURUSD", "USDJPY", "GBPUSD", "NAS100")


def day_samples(path: Path, with_targets=True):
    """Raw tick sequences and targets for the decision points of one day."""
    (ms, bid, ask), _ = decode_day(path.read_bytes())
    if len(ms) < SEQ * 4:
        return None
    mid = (bid + ask) / 2.0
    spr = np.maximum(ask - bid, 1).astype(np.float64)
    dmid = np.diff(mid, prepend=mid[0])
    dt = np.log1p(np.diff(ms, prepend=ms[0]).clip(0)).astype(np.float64)
    # The day's typical spread so far (expanding mean; causal).
    med = np.cumsum(spr) / np.arange(1, len(spr) + 1)
    grid = np.arange(ms[0] + 1800_000, ms[-1] - max(HORIZONS) * 1000, STEP_S * 1000)
    at = np.searchsorted(ms, grid, side="right") - 1  # last tick known at the decision
    at = at[at >= SEQ]
    at = np.unique(at)
    if len(at) == 0:
        return None
    idx = at[:, None] + np.arange(-SEQ + 1, 1)[None, :]
    s_now = spr[at]
    x = np.stack([
        np.clip(dmid[idx] / s_now[:, None], -8, 8),
        dt[idx],
        spr[idx] / med[at][:, None],
    ], axis=-1).astype(np.float32)
    out = dict(x=x, spread=s_now.astype(np.float32))
    if with_targets:
        ys, vs = [], []
        csum_abs = np.cumsum(np.abs(dmid))
        for h in HORIZONS:
            j = np.searchsorted(ms, ms[at] + h * 1000, side="right") - 1
            ys.append((mid[j] - mid[at]) / s_now)
            vs.append(np.log1p((csum_abs[j] - csum_abs[at]) / s_now))
        out["y"] = np.stack(ys, 1).astype(np.float32)
        out["v"] = np.stack(vs, 1).astype(np.float32)
        out["v0"] = np.log1p(np.abs(dmid[idx]).sum(1) / s_now).astype(np.float32)
    return out


def year_days(archive: Path, sym: str, year: int, n: int, seed: int):
    days = sorted((archive / sym).glob(f"{year}-*.ticks"))
    days = [d for d in days if d.stat().st_size > 2000]
    rng = np.random.default_rng(seed + year)
    if len(days) > n:
        days = [days[i] for i in sorted(rng.choice(len(days), n, replace=False))]
    return days


def load(archive, sym, years, n, seed=0):
    parts = [p for y in years for d in year_days(archive, sym, y, n, seed)
             if (p := day_samples(d)) is not None]
    if not parts:
        return None
    return {k: np.concatenate([p[k] for p in parts]) for k in parts[0]}


def by_year(archive, sym, years, n):
    return {y: load(archive, sym, [y], n) for y in years}


# ----------------------------------------------------------------- models

def ridge_fit(X, Y, lam=10.0):
    mu, sd = X.mean(0), X.std(0) + 1e-6
    Z = (X - mu) / sd
    W = np.linalg.solve(Z.T @ Z + lam * np.eye(Z.shape[1]), Z.T @ (Y - Y.mean(0)))
    b = Y.mean(0)
    return lambda Xn: ((Xn - mu) / sd) @ W + b


def flat(x):
    return x.reshape(len(x), -1)


def torch_mods():
    import torch
    import torch.nn as nn
    torch.set_num_threads(max(1, __import__("os").cpu_count() - 1))
    torch.manual_seed(0)

    class Enc(nn.Module):
        def __init__(self, hid=48):
            super().__init__()
            self.inp = nn.Linear(3, hid)
            self.gru = nn.GRU(hid, hid, batch_first=True)

        def forward(self, x):
            h, _ = self.gru(torch.relu(self.inp(x)))
            return h  # (B, T, hid)

    return torch, nn, Enc


def train_loop(torch, params, loss_fn, n, epochs, bs=512, lr=2e-3):
    opt = torch.optim.Adam(params, lr=lr)
    for ep in range(epochs):
        perm = torch.randperm(n)
        tot = 0.0
        for i in range(0, n, bs):
            b = perm[i:i + bs]
            loss = loss_fn(b)
            opt.zero_grad()
            loss.backward()
            opt.step()
            tot += float(loss.detach()) * len(b)
        print(f"      epoch {ep + 1}/{epochs} loss {tot / n:.4f}", flush=True)


def gru_supervised(tr):
    torch, nn, Enc = torch_mods()
    enc = Enc()
    head = nn.Linear(48, 2 * len(HORIZONS))
    X = torch.from_numpy(tr["x"])
    ysd = tr["y"].std(0) + 1e-6
    T = torch.from_numpy(np.concatenate([tr["y"] / ysd, tr["v"] - tr["v"].mean(0)], 1))

    def loss(b):
        return nn.functional.mse_loss(head(enc(X[b])[:, -1]), T[b])

    train_loop(torch, list(enc.parameters()) + list(head.parameters()), loss, len(X), epochs=4)
    enc.eval()

    def pred(x):
        with torch.no_grad():
            out = np.concatenate([head(enc(torch.from_numpy(x[i:i + 4096]))[:, -1]).numpy()
                                  for i in range(0, len(x), 4096)])
        k = len(HORIZONS)
        return out[:, :k] * ysd, out[:, k:] + tr["v"].mean(0)
    return pred


def gru_pretrained(pre_x):
    """Next-event pretraining: from ticks 1..t predict tick t+1's mid change and wait."""
    torch, nn, Enc = torch_mods()
    enc = Enc()
    head = nn.Linear(48, 2)
    X = torch.from_numpy(pre_x)

    def loss(b):
        xb = X[b]
        h = enc(xb[:, :-1])
        return nn.functional.mse_loss(head(h), xb[:, 1:, :2])

    train_loop(torch, list(enc.parameters()) + list(head.parameters()), loss, len(X), epochs=3)
    enc.eval()

    def embed(x):
        with torch.no_grad():
            return np.concatenate([enc(torch.from_numpy(x[i:i + 4096]))[:, -1].numpy()
                                   for i in range(0, len(x), 4096)])
    return embed


# ------------------------------------------------------------- evaluation

def trade(pred, y, k):
    side = np.where(pred > k, 1.0, np.where(pred < -k, -1.0, 0.0))
    on = side != 0
    pnl = side[on] * y[on] - 1.0  # in spreads, one full spread paid
    gross = side[on] * y[on]
    return pnl, gross


def summary(pnl):
    w, l = pnl[pnl > 0].sum(), -pnl[pnl < 0].sum()
    return dict(calls=int(len(pnl)), net=round(float(pnl.sum()), 1),
                pf=round(float(w / l) if l > 0 else (9.99 if w > 0 else 0.0), 3))


def pick_k(pred, y):
    best = (0.0, np.inf)
    for q in (0.5, 0.8, 0.9, 0.95, 0.98, 0.99, 0.995):
        k = float(np.quantile(np.abs(pred), q))
        pnl, _ = trade(pred, y, k)
        if len(pnl) >= 20 and pnl.sum() > best[0]:
            best = (float(pnl.sum()), k)
    return best[1]


def evaluate(name, predict_dir, pick, tests, out, sym):
    for hi, h in enumerate(HORIZONS):
        k = pick_k(predict_dir(pick["x"])[:, hi], pick["y"][:, hi])
        folds, corrs, gross_all = [], [], []
        for y, d in tests.items():
            p = predict_dir(d["x"])[:, hi]
            corrs.append(float(np.corrcoef(p, d["y"][:, hi])[0, 1]))
            if np.isfinite(k):
                pnl, gross = trade(p, d["y"][:, hi], k)
                gross_all.append(gross)
                folds.append(dict(label=str(y), **summary(pnl)))
        calls = sum(f["calls"] for f in folds)
        allp = np.concatenate([trade(predict_dir(d["x"])[:, hi], d["y"][:, hi], k)[0] for d in tests.values()]) if np.isfinite(k) else np.zeros(0)
        s = summary(allp)
        up = sum(f["net"] > 0 for f in folds)
        ok = calls >= 50 and s["net"] > 0 and s["pf"] >= 1.10 and up >= 3
        g = np.concatenate(gross_all) if gross_all else np.zeros(0)
        breakeven = round(float(g.mean()), 3) if len(g) else None  # spreads a trade earns before cost
        row = dict(market=sym, arm=name, horizon_s=h, corr=[round(c, 4) for c in corrs], k=k,
                   **s, years_up=f"{up}/{len(folds)}", gross_per_trade_spreads=breakeven,
                   gate="PASS" if ok else "FAIL", folds=folds)
        out.append(row)
        print(f"  {sym} {name} H={h:>4}s corr {np.mean(corrs):+.4f}  {s['calls']:>6}t net {s['net']:>+9.1f} spreads "
              f"PF {s['pf']:.2f} years up {up}/{len(folds)}  gross/trade {breakeven}  {row['gate']}", flush=True)


def vol_eval(name, predict_vol, tests, out, sym):
    for hi, h in enumerate(HORIZONS):
        r2 = []
        for d in tests.values():
            t = d["v"][:, hi]
            p = predict_vol(d)[:, hi]
            r2.append(1 - ((t - p) ** 2).mean() / t.var())
        out.append(dict(market=sym, arm=name, horizon_s=h, vol_r2=[round(float(r), 4) for r in r2]))
        print(f"  {sym} {name} vol H={h:>4}s R2 by test year {[round(float(r), 3) for r in r2]}", flush=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--archive", type=Path, required=True)
    ap.add_argument("--markets", default=",".join(MARKETS))
    ap.add_argument("--arms", default="L,G,P,V")
    ap.add_argument("--days", type=int, default=DAYS_PER_YEAR, help="days sampled per year (smoke tests use fewer)")
    ap.add_argument("--out", type=Path, default=Path("build/tick_experiment.json"))
    args = ap.parse_args()
    arms = set(args.arms.split(","))
    results = []
    for sym in args.markets.split(","):
        print(f"\n== {sym}: loading", flush=True)
        tr = load(args.archive, sym, TRAIN_YEARS, args.days)
        pick = load(args.archive, sym, [PICK_YEAR], args.days)
        tests = {y: d for y, d in by_year(args.archive, sym, TEST_YEARS, args.days).items() if d is not None}
        if tr is None or pick is None or len(tests) < 3:
            print(f"  {sym}: not enough data, skipped")
            continue
        print(f"  train {len(tr['x'])}  pick {len(pick['x'])}  test {[len(d['x']) for d in tests.values()]}", flush=True)
        if "V" in arms:
            # Baseline: the last SEQ ticks' realised movement, linearly scaled per horizon on train.
            fits = [np.polyfit(tr["v0"], tr["v"][:, i], 1) for i in range(len(HORIZONS))]
            vol_eval("V", lambda d: np.stack([np.polyval(f, d["v0"]) for f in fits], 1), tests, results, sym)
        if "L" in arms:
            f = ridge_fit(flat(tr["x"]), tr["y"])
            evaluate("L", lambda x: f(flat(x)), pick, tests, results, sym)
            fv = ridge_fit(flat(tr["x"]), tr["v"])
            vol_eval("L", lambda d: fv(flat(d["x"])), tests, results, sym)
        if "G" in arms:
            print("  G: training GRU", flush=True)
            g = gru_supervised(tr)
            evaluate("G", lambda x: g(x)[0], pick, tests, results, sym)
            vol_eval("G", lambda d: g(d["x"])[1], tests, results, sym)
        if "P" in arms:
            print("  P: pretraining on 2009-2020 ticks", flush=True)
            pre = load(args.archive, sym, PRETRAIN_YEARS, max(3, args.days * PRETRAIN_DAYS_PER_YEAR // DAYS_PER_YEAR), seed=7)
            emb = gru_pretrained(pre["x"])
            etr = emb(tr["x"])
            fd, fv = ridge_fit(etr, tr["y"]), ridge_fit(etr, tr["v"])
            evaluate("P", lambda x: fd(emb(x)), pick, tests, results, sym)
            vol_eval("P", lambda d: fv(emb(d["x"])), tests, results, sym)
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(json.dumps(results, indent=1))
    passed = [r for r in results if r.get("gate") == "PASS"]
    print(f"\n{len(passed)} market/arm/horizon combinations passed the gate")
    for r in passed:
        print("  PASS", r["market"], r["arm"], r["horizon_s"], r["net"], r["pf"], r["years_up"])


if __name__ == "__main__":
    main()
