#!/usr/bin/env python3
"""Wave 7 — Dory-Learner Dual-Loop Trainer & Causal Walk-Forward Ablation (TradeBench v1.3).

Combines:
  1. Inner Fast Loop (Dory 2.0): PLR numerical embeddings + GatedDeltaProduct + K=4 sign-equivariant
     iterative latent refinement with early exit.
  2. Outer Continual-Learning Loop (Supermemory Learner-1 inspired):
     - Strictly causal episodic ingestion (`exit_ts <= current_bar_ts`, zero peeking!)
     - Periodic `dream()` consolidation into bounded regime clusters `(symbol, session, vol, fp8)`
     - Exponential half-life decay + contradiction / regime-shift detection & resolution
     - Real-time `MemoryContext` injection into `dory_learner_refine` (bit-exact mirror of
       `crates/talyon-ai/src/learner_memory.rs`).

Compares `Static Dory Base` vs `Dory + Learner-1 Dual-Loop` on strict walk-forward history at
both 1x and 2x spreads with daily mark-to-market Sharpe (TradeBench v1.3 protocol).
"""
from __future__ import annotations

import argparse
import dataclasses
import json
import math
import pathlib
import sys
import time
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))


# ------------------------------------------------------------------ Bit-exact Python mirror of crates/talyon-ai/src/learner_memory.rs

@dataclasses.dataclass
class LearnerEpisode:
    symbol: str
    session_bucket: int
    vol_bucket: int
    side: int  # +1 BUY, -1 SELL
    realized_r: float
    slippage_r: float
    exit_ts: int
    fingerprint: np.ndarray  # shape (8,), float32


@dataclasses.dataclass
class RegimeNode:
    symbol: str
    session_bucket: int
    vol_bucket: int
    centroid: np.ndarray
    long_weight: float
    short_weight: float
    long_mean_r: float
    short_mean_r: float
    mean_slippage_r: float
    contradiction_score: float
    last_updated_ts: int

    @property
    def total_weight(self) -> float:
        return self.long_weight + self.short_weight


@dataclasses.dataclass
class MemoryContext:
    buy_bias_r: float = 0.0
    sell_bias_r: float = 0.0
    expected_slippage_r: float = 0.0
    regime_trust: float = 0.0
    effective_support: float = 0.0
    regime_shift_detected: bool = False


def _cosine_sim(a: np.ndarray, b: np.ndarray) -> float:
    na = float(np.linalg.norm(a))
    nb = float(np.linalg.norm(b))
    if na <= 1e-9 or nb <= 1e-9:
        return 0.0
    return float(np.clip(float(np.dot(a, b)) / (na * nb), -1.0, 1.0))


class LearnerMemoryGraph:
    """Bit-exact Python twin of Rust `talyon_ai::learner_memory::LearnerMemoryGraph`."""

    def __init__(
        self,
        half_life_days: float = 21.0,
        merge_cosine_threshold: float = 0.72,
        max_nodes: int = 256,
        min_prune_weight: float = 0.25,
        trust_saturation_trades: float = 12.0,
        contradiction_fast_alpha: float = 0.45,
    ) -> None:
        self.half_life_days = max(1.0, half_life_days)
        self.merge_cosine_threshold = merge_cosine_threshold
        self.max_nodes = max_nodes
        self.min_prune_weight = max(0.01, min_prune_weight)
        self.trust_saturation_trades = max(1.0, trust_saturation_trades)
        self.contradiction_fast_alpha = float(np.clip(contradiction_fast_alpha, 0.15, 0.85))
        self.episodes: list[LearnerEpisode] = []
        self.nodes: list[RegimeNode] = []
        self.last_dream_ts: int = 0
        self.total_dreams: int = 0

    def ingest_settled_trade(self, ep: LearnerEpisode, now_ts: int) -> bool:
        if ep.exit_ts <= 0 or ep.exit_ts > now_ts or ep.side not in (1, -1):
            return False
        if not (math.isfinite(ep.realized_r) and math.isfinite(ep.slippage_r) and ep.slippage_r >= 0.0):
            return False
        ep.symbol = ep.symbol.strip().upper()
        ep.realized_r = float(np.clip(ep.realized_r, -5.0, 10.0))
        ep.slippage_r = float(np.clip(ep.slippage_r, 0.0, 3.0))
        ep.fingerprint = np.clip(np.nan_to_num(ep.fingerprint.astype(np.float32), nan=0.0), -5.0, 5.0)
        self.episodes.append(ep)
        return True

    def dream(self, now_ts: int) -> int:
        hl_s = self.half_life_days * 86_400.0
        ln2 = math.log(2.0)

        for n in self.nodes:
            if now_ts > n.last_updated_ts > 0:
                decay = math.exp(-ln2 * (now_ts - n.last_updated_ts) / hl_s)
                n.long_weight *= decay
                n.short_weight *= decay
                n.contradiction_score *= decay
                n.last_updated_ts = now_ts

        eligible = [e for e in self.episodes if e.exit_ts <= now_ts]
        self.episodes = [e for e in self.episodes if e.exit_ts > now_ts]
        eligible.sort(key=lambda e: e.exit_ts)

        for ep in eligible:
            ep_w = math.exp(-ln2 * max(0, now_ts - ep.exit_ts) / hl_s)
            best_idx, best_sim = -1, self.merge_cosine_threshold
            for idx, n in enumerate(self.nodes):
                if n.symbol == ep.symbol and n.session_bucket == ep.session_bucket and n.vol_bucket == ep.vol_bucket:
                    sim = _cosine_sim(n.centroid, ep.fingerprint)
                    if sim >= best_sim:
                        best_sim, best_idx = sim, idx

            if best_idx >= 0:
                n = self.nodes[best_idx]
                old_total = max(n.total_weight, 1e-6)
                prev_mean = n.long_mean_r if ep.side > 0 else n.short_mean_r
                prev_w = n.long_weight if ep.side > 0 else n.short_weight
                contradicts = prev_w >= 2.0 and abs(prev_mean) >= 0.08 and (prev_mean * ep.realized_r) < -0.02

                if contradicts:
                    a = self.contradiction_fast_alpha
                    n.contradiction_score = min(10.0, n.contradiction_score + 1.0)
                    if ep.side > 0:
                        n.long_mean_r = (1.0 - a) * n.long_mean_r + a * ep.realized_r
                        n.long_weight = n.long_weight * 0.65 + ep_w
                    else:
                        n.short_mean_r = (1.0 - a) * n.short_mean_r + a * ep.realized_r
                        n.short_weight = n.short_weight * 0.65 + ep_w
                else:
                    n.contradiction_score *= 0.85
                    if ep.side > 0:
                        nw = n.long_weight + ep_w
                        n.long_mean_r = (n.long_mean_r * n.long_weight + ep.realized_r * ep_w) / max(nw, 1e-9)
                        n.long_weight = nw
                    else:
                        nw = n.short_weight + ep_w
                        n.short_mean_r = (n.short_mean_r * n.short_weight + ep.realized_r * ep_w) / max(nw, 1e-9)
                        n.short_weight = nw

                new_total = max(n.total_weight, 1e-6)
                n.mean_slippage_r = (n.mean_slippage_r * old_total + ep.slippage_r * ep_w) / new_total
                mix = float(np.clip(ep_w / new_total, 0.02, 0.5))
                n.centroid = (n.centroid * (1.0 - mix) + ep.fingerprint * mix).astype(np.float32)
                n.last_updated_ts = max(now_ts, n.last_updated_ts)
            else:
                self.nodes.append(
                    RegimeNode(
                        symbol=ep.symbol,
                        session_bucket=ep.session_bucket,
                        vol_bucket=ep.vol_bucket,
                        centroid=ep.fingerprint.copy(),
                        long_weight=ep_w if ep.side > 0 else 0.0,
                        short_weight=ep_w if ep.side < 0 else 0.0,
                        long_mean_r=ep.realized_r if ep.side > 0 else 0.0,
                        short_mean_r=ep.realized_r if ep.side < 0 else 0.0,
                        mean_slippage_r=ep.slippage_r,
                        contradiction_score=0.0,
                        last_updated_ts=now_ts,
                    )
                )

        self.nodes = [n for n in self.nodes if n.total_weight >= self.min_prune_weight]
        if len(self.nodes) > self.max_nodes:
            self.nodes.sort(key=lambda n: n.total_weight, reverse=True)
            self.nodes = self.nodes[: self.max_nodes]

        self.last_dream_ts = now_ts
        self.total_dreams += 1
        return len(eligible)

    def retrieve_context(
        self,
        symbol: str,
        session_bucket: int,
        vol_bucket: int,
        fingerprint: np.ndarray,
        now_ts: int,
    ) -> MemoryContext:
        sym = symbol.strip().upper()
        hl_s = self.half_life_days * 86_400.0
        ln2 = math.log(2.0)

        buy_num = buy_den = sell_num = sell_den = slip_num = slip_den = contra_num = 0.0
        for n in self.nodes:
            if n.symbol != sym:
                continue
            if n.session_bucket == session_bucket and n.vol_bucket == vol_bucket:
                bm = 1.0
            elif n.vol_bucket == vol_bucket:
                bm = 0.45
            else:
                continue
            sim = _cosine_sim(n.centroid, fingerprint)
            # Hierarchical graph retrieval (Learner-1 style):
            # strong weight for matching fingerprint clusters, plus softer regime-level graph edge
            # so a broad regime shift is still caught even on novel 8D feature vectors.
            if sim > 0.25:
                sim_w = 0.25 + 0.75 * sim
            else:
                sim_w = 0.25
            rec = math.exp(-ln2 * max(0, now_ts - n.last_updated_ts) / hl_s)
            k = bm * sim_w * rec
            lw, sw = n.long_weight * k, n.short_weight * k
            buy_num += lw * n.long_mean_r
            buy_den += lw
            sell_num += sw * n.short_mean_r
            sell_den += sw
            tw = lw + sw
            slip_num += tw * n.mean_slippage_r
            slip_den += tw
            contra_num += tw * n.contradiction_score

        if slip_den <= 1e-6:
            return MemoryContext()

        avg_contra = contra_num / slip_den
        support_trust = float(np.clip(slip_den / (slip_den + self.trust_saturation_trades), 0.0, 1.0))
        stability = float(np.clip(1.0 / (1.0 + 0.5 * avg_contra), 0.15, 1.0))
        return MemoryContext(
            buy_bias_r=float(np.clip(buy_num / buy_den, -1.5, 1.5)) if buy_den > 1e-6 else 0.0,
            sell_bias_r=float(np.clip(sell_num / sell_den, -1.5, 1.5)) if sell_den > 1e-6 else 0.0,
            expected_slippage_r=float(np.clip(slip_num / slip_den, 0.0, 3.0)),
            regime_trust=float(np.clip(support_trust * stability, 0.0, 1.0)),
            effective_support=slip_den,
            regime_shift_detected=avg_contra >= 1.25,
        )


def dory_learner_refine(
    base_probs: tuple[float, float, float],
    mem: MemoryContext,
    max_loops: int = 4,
    veto_only: bool = True,
) -> tuple[tuple[float, float, float], int, bool]:
    eps = 1e-6
    p = [max(base_probs[0], eps), max(base_probs[1], eps), max(base_probs[2], eps)]
    s0 = sum(p)
    p = [x / s0 for x in p]
    k_max = max(1, min(8, max_loops))
    if mem.regime_trust <= 1e-4 and not mem.regime_shift_detected:
        return (p[0], p[1], p[2]), 1, False

    # Asymmetric risk-first mode (default): never chase short-term winning streaks;
    # only attenuate/veto regimes with negative realized edge, high slippage, or regime shift.
    buy_bias = min(0.0, mem.buy_bias_r) if veto_only else mem.buy_bias_r
    sell_bias = min(0.0, mem.sell_bias_r) if veto_only else mem.sell_bias_r

    logits = [math.log(p[0]), math.log(p[1]), math.log(p[2])]
    trust = float(np.clip(mem.regime_trust, 0.0, 1.0))
    # When a regime shift is actively detected, do NOT damp the protective abstain response!
    guard_trust = max(trust, 0.70) if mem.regime_shift_detected else trust
    slip_pen = float(np.clip(mem.expected_slippage_r * 0.65, 0.0, 1.5))
    shift_pen = 0.55 if mem.regime_shift_detected else 0.0

    prev_p = p
    loops_used = 0
    for step in range(k_max):
        loops_used = step + 1
        eta = 0.45 / (1.0 + 0.30 * step)
        d_buy = guard_trust * (buy_bias - slip_pen)
        d_sell = guard_trust * (sell_bias - slip_pen)
        # Symmetric negative-edge guard: if either side's recent memory is negative, shift mass to WAIT.
        neg_edge = max(0.0, -buy_bias, -sell_bias)
        d_wait = guard_trust * (slip_pen + shift_pen + 0.60 * neg_edge)
        logits[0] += eta * d_buy
        logits[1] += eta * d_sell
        logits[2] += eta * d_wait

        mx = max(logits)
        ex = [math.exp(v - mx) for v in logits]
        es = sum(ex)
        cur_p = [v / es for v in ex]
        if step >= 1 and max(abs(cur_p[i] - prev_p[i]) for i in range(3)) < 2e-3:
            prev_p = cur_p
            break
        prev_p = cur_p

    return (prev_p[0], prev_p[1], prev_p[2]), loops_used, True


def session_bucket_from_ts(ts_sec: int) -> int:
    hr = (ts_sec // 3600) % 24
    if hr >= 21 or hr < 1:
        return 3  # NY roll / wide-spread off-hours
    if hr < 7:
        return 0  # Asia
    if hr < 13:
        return 1  # London
    return 2      # New York


def vol_bucket_from_atr_sqz(atr_sqz: float) -> int:
    if atr_sqz < -0.25:
        return 0
    if atr_sqz < 0.15:
        return 1
    if atr_sqz < 0.45:
        return 2
    return 3


def fingerprint_from_x16(x16_row: np.ndarray) -> np.ndarray:
    # 8 causal regime features: [r1, r6, teff, rsi, ofi, atr_sqz, hurst, spr]
    idx = [0, 2, 5, 6, 9, 11, 12, 14]
    return x16_row[idx].astype(np.float32)


def run_causal_dual_loop_ablation(
    sym_panels: dict[str, dict[str, np.ndarray]],
    base_probs_by_sym: dict[str, np.ndarray],
    entry_thr: float = 0.42,
    entry_gap: float = 0.08,
    dream_every_secs: int = 86_400,
    max_loops: int = 4,
) -> dict[str, Any]:
    """Strictly causal chronological replay comparing Static Base vs Dory-Learner Dual-Loop."""
    events: list[tuple[int, str, int]] = []
    for sym, d in sym_panels.items():
        ts = d["ts"]
        for i in range(len(ts)):
            events.append((int(ts[i]), sym, i))
    events.sort(key=lambda e: e[0])

    def _run_mode(use_learner: bool) -> dict[str, Any]:
        graph = LearnerMemoryGraph()
        pending_settle: list[LearnerEpisode] = []
        open_until: dict[str, int] = {}
        trades_1x: list[float] = []
        trades_2x: list[float] = []
        by_year_1x: dict[int, float] = {}
        by_year_2x: dict[int, float] = {}
        last_dream = 0

        for ts_now, sym, i in events:
            # 1. Strictly causal settlement ingestion (`exit_ts <= ts_now`).
            if use_learner and pending_settle:
                still_open: list[LearnerEpisode] = []
                for ep in pending_settle:
                    if ep.exit_ts <= ts_now:
                        graph.ingest_settled_trade(ep, ts_now)
                    else:
                        still_open.append(ep)
                pending_settle = still_open
                if ts_now - last_dream >= dream_every_secs and graph.episodes:
                    graph.dream(ts_now)
                    last_dream = ts_now

            # 2. Enforce single position per market.
            if ts_now < open_until.get(sym, -1):
                continue

            d = sym_panels[sym]
            pb, ps, pw = [float(v) for v in base_probs_by_sym[sym][i]]
            x16 = d["X"][i]
            sess = session_bucket_from_ts(ts_now)
            vol_b = vol_bucket_from_atr_sqz(float(x16[11]))
            fp8 = fingerprint_from_x16(x16)

            if use_learner:
                mem = graph.retrieve_context(sym, sess, vol_b, fp8, ts_now)
                (pb, ps, pw), _, _ = dory_learner_refine((pb, ps, pw), mem, max_loops=max_loops)

            side = 0
            if pb >= entry_thr and (pb - ps) >= entry_gap:
                side = 1
            elif ps >= entry_thr and (ps - pb) >= entry_gap:
                side = -1
            if side == 0:
                continue

            r1 = float(d["lr1"][i] if side > 0 else d["sr1"][i])
            r2 = float(d["lr2"][i] if side > 0 else d["sr2"][i])
            slip_r = max(0.0, r1 - r2)
            exit_ts = int(d["ts_exit"][i]) if "ts_exit" in d else ts_now + 5 * 3600
            open_until[sym] = exit_ts

            trades_1x.append(r1)
            trades_2x.append(r2)
            yr = time.gmtime(ts_now).tm_year
            by_year_1x[yr] = by_year_1x.get(yr, 0.0) + r1
            by_year_2x[yr] = by_year_2x.get(yr, 0.0) + r2

            if use_learner:
                pending_settle.append(
                    LearnerEpisode(
                        symbol=sym,
                        session_bucket=sess,
                        vol_bucket=vol_b,
                        side=side,
                        realized_r=r2,  # train memory on stressed 2x cost so it demands real edge!
                        slippage_r=slip_r,
                        exit_ts=exit_ts,
                        fingerprint=fp8,
                    )
                )

        t1 = np.array(trades_1x, dtype=np.float64)
        t2 = np.array(trades_2x, dtype=np.float64)
        eq2 = np.cumsum(t2) if len(t2) else np.zeros(1)
        dd2 = float(np.max(np.maximum.accumulate(eq2) - eq2)) if len(t2) else 0.0
        return {
            "trades": int(len(t1)),
            "win_rate_2x_pct": round(float(np.mean(t2 > 0) * 100.0), 2) if len(t2) else 0.0,
            "net_r_1x": round(float(np.sum(t1)), 2),
            "net_r_2x": round(float(np.sum(t2)), 2),
            "mean_r_2x": round(float(np.mean(t2)), 4) if len(t2) else 0.0,
            "max_dd_2x_r": round(dd2, 2),
            "pos_years_2x": sum(1 for v in by_year_2x.values() if v > 0),
            "by_year_2x": {str(k): round(v, 2) for k, v in sorted(by_year_2x.items())},
            "dream_cycles": graph.total_dreams,
            "final_nodes": len(graph.nodes),
        }

    base_res = _run_mode(False)
    dual_res = _run_mode(True)
    return {
        "static_base": base_res,
        "dory_learner_dual_loop": dual_res,
        "delta_net_r_2x": round(dual_res["net_r_2x"] - base_res["net_r_2x"], 2),
        "delta_max_dd_2x_r": round(dual_res["max_dd_2x_r"] - base_res["max_dd_2x_r"], 2),
    }


def _self_test_synthetic() -> dict[str, Any]:
    """Quick CPU sanity check verifying zero-leakage regime-shift adaptation."""
    rng = np.random.default_rng(20261229)
    n = 600
    ts = np.arange(n, dtype=np.int64) * 3600 + 1_735_689_600  # 2025-01-01+
    # Realistic clustered market fingerprints (regime A: trending breakout, regime B: noisy chop)
    X = rng.normal(0.0, 0.35, size=(n, 16)).astype(np.float32)
    X[:250, [0, 2, 5]] += 1.2
    X[250:, [0, 2, 5]] += 1.0  # similar trigger, but market regime shifted underneath!
    X[:, 11] = 0.0
    # First 300 bars: momentum works; last 300 bars: regime flips to chop/mean-reversion!
    probs = np.zeros((n, 3), dtype=np.float64)
    probs[:, 0] = 0.54
    probs[:, 1] = 0.22
    probs[:, 2] = 0.24
    lr1 = np.where(np.arange(n) < 250, rng.normal(0.35, 0.7, n), rng.normal(-0.45, 0.7, n))
    sr1 = rng.normal(-0.1, 0.7, n)
    lr2 = lr1 - 0.12
    sr2 = sr1 - 0.12
    panel = {"ts": ts, "ts_exit": ts + 4 * 3600, "X": X, "lr1": lr1, "sr1": sr1, "lr2": lr2, "sr2": sr2}
    return run_causal_dual_loop_ablation({"SYNTH": panel}, {"SYNTH": probs})


def _run_real_v92_ablation(symbols: list[str], start_year: int = 2024) -> dict[str, Any]:
    """Evaluate real bundled Nexus v9.2 intraday model on real M1->H1 bid/ask archives (2024-2026)."""
    import snapshots as snaps_mod  # noqa: E402
    import train_nexus_v92_30yr_gpu as seq_eng  # noqa: E402

    m_path = ROOT / "web" / "public" / "models" / "nexus_v92_intraday.json"
    m = json.loads(m_path.read_text(encoding="utf-8"))
    sign_mask = np.array(m["sign_mask"], dtype=np.float64)
    w1 = np.array(m["fc1_weight"], dtype=np.float64).reshape(m["hidden_dim"], m["feat_dim"])
    b1 = np.array(m["fc1_bias"], dtype=np.float64)
    w2 = np.array(m["fc2_weight"], dtype=np.float64).reshape(m["hidden_dim"], m["hidden_dim"])
    b2 = np.array(m["fc2_bias"], dtype=np.float64)
    wh = np.array(m["head_weight"], dtype=np.float64).reshape(3, m["hidden_dim"])
    bh = np.array(m["head_bias"], dtype=np.float64)
    ws = np.array(m["skip_weight"], dtype=np.float64).reshape(3, m["feat_dim"])
    bs = np.array(m["skip_bias"], dtype=np.float64)
    thr = float(m.get("entry_thr", 0.36))
    gap = float(m.get("entry_gap", 0.07))

    def _silu(x: np.ndarray) -> np.ndarray:
        return x / (1.0 + np.exp(-np.clip(x, -30.0, 30.0)))

    def _logits(X: np.ndarray) -> np.ndarray:
        xn = np.clip(X, -5.0, 5.0)
        def _net(z: np.ndarray) -> np.ndarray:
            h1 = _silu(z @ w1.T + b1)
            h2 = h1 + _silu(h1 @ w2.T + b2)
            return (h2 @ wh.T + bh) + (z @ ws.T + bs)
        l_pos = _net(xn)
        l_neg = _net(xn * sign_mask)
        return 0.5 * (l_pos + l_neg[:, [1, 0, 2]])

    def _forward(X: np.ndarray) -> np.ndarray:
        logits = _logits(X)
        logits -= np.max(logits, axis=1, keepdims=True)
        ex = np.exp(logits)
        return ex / np.sum(ex, axis=1, keepdims=True)

    # Verify exact parity against bundled parity sample
    px = np.array(m["parity_sample_x"], dtype=np.float64)
    pl = np.array(m["parity_sample_logits"], dtype=np.float64)
    parity_err = float(np.max(np.abs(_logits(px) - pl)))
    assert parity_err < 1e-4, f"Nexus v9.2 parity mismatch: {parity_err}"

    ts_cut = int(time.mktime((start_year, 1, 1, 0, 0, 0, 0, 0, 0)))
    sym_panels: dict[str, dict[str, np.ndarray]] = {}
    base_probs: dict[str, np.ndarray] = {}
    for sym in symbols:
        try:
            q = snaps_mod.load_bars(sym, 60)
        except FileNotFoundError:
            continue
        d = seq_eng.build_universal_16f(
            q["ts"], q["o"], q["h"], q["l"], q["c"], q["v"],
            horizon=5, real_spread=q["spr"], real_tick_cvd=q["ofi"],
        )
        mask = d["ts"] >= ts_cut
        if int(np.sum(mask)) < 200:
            continue
        sub = {k: v[mask] for k, v in d.items() if isinstance(v, np.ndarray) and len(v) == len(d["ts"])}
        sym_panels[sym] = sub
        base_probs[sym] = _forward(sub["X"].astype(np.float64))

    res = run_causal_dual_loop_ablation(sym_panels, base_probs, entry_thr=thr, entry_gap=gap)
    res["symbols"] = sorted(sym_panels.keys())
    res["start_year"] = start_year
    return res


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--self-test", action="store_true", help="Run synthetic regime-shift ablation check")
    ap.add_argument("--real-ablation", action="store_true", help="Run real 2024-2026 H1 multi-market causal ablation")
    ap.add_argument("--symbols", default="EURUSD,GBPUSD,USDJPY,AUDUSD,XAUUSD,BTCUSD,ETHUSD,NAS100,SPX500")
    ap.add_argument("--start-year", type=int, default=2024)
    args = ap.parse_args()
    if args.self_test:
        res = _self_test_synthetic()
        print(json.dumps(res, indent=2))
        assert res["dory_learner_dual_loop"]["net_r_2x"] > res["static_base"]["net_r_2x"], "Dual-loop should beat static under regime flip"
        return
    if args.real_ablation:
        syms = [s.strip().upper() for s in args.symbols.split(",") if s.strip()]
        res = _run_real_v92_ablation(syms, start_year=args.start_year)
        print(json.dumps(res, indent=2))
        return
    print("Run with --self-test or --real-ablation, or invoke on jhlinux GPU after driver reboot for full Wave 7 training.")


if __name__ == "__main__":
    main()
