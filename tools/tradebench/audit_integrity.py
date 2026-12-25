#!/usr/bin/env python3
r"""Talyon-TradeBench v1.0 — Strict Zero-Leakage, Conditional-Neutrality & Integrity Auditor.

PEER-REVIEW HARDENED:
  1. FAILS HARD (exit code 1) if ANY required pack, report, or standalone weight file is missing.
  2. Future-Truncation Causal Invariance Proof (`max_abs_diff == 0.00e+00`) on `build_universal_16f`.
  3. Exact Standalone Open-Weight Parity, Sign-Equivariance, and Non-Degeneracy check.
  4. Strict Constant-Button (`<= +1.0R`) AND Hindsight Conditional `(side, cur_r)` Neutrality Gate (`<= +5.0R` across 6 cells, below RW noise floor)!
  5. Complete SHA-256 Reproducibility Manifest across all scripts, packs, reports, and weights.
"""
from __future__ import annotations

import hashlib
import json
import pathlib
import sys
import time

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import train_nexus_v92_30yr_gpu as seq_eng  # noqa: E402
import verify_open_weights as vow  # noqa: E402

OUT_SHA = ROOT / "docs" / "releases" / "tradebench_v1_checksums.json"


def test_future_truncation_causality() -> tuple[bool, float]:
    rng = np.random.default_rng(2026)
    n = 400
    ts = np.arange(n, dtype=np.int64) * 3600 + 1700000000
    c = 100.0 * np.exp(np.cumsum(rng.normal(0.0, 0.005, size=n)))
    o = np.r_[c[0], c[:-1]]
    h = np.maximum(o, c) * (1.0 + rng.uniform(0.0, 0.003, size=n))
    l = np.minimum(o, c) * (1.0 - rng.uniform(0.0, 0.003, size=n))
    v = rng.uniform(100.0, 5000.0, size=n)
    spr = rng.uniform(0.005, 0.05, size=n)
    cvd = rng.normal(0.0, 0.8, size=n)

    full = seq_eng.build_universal_16f(ts, o, h, l, c, v, horizon=5, cost_atr=0.0, real_spread=spr, real_tick_cvd=cvd)
    c_m, o_m, h_m, l_m, v_m, sp_m, cv_m = c.copy(), o.copy(), h.copy(), l.copy(), v.copy(), spr.copy(), cvd.copy()
    c_m[-50:] *= 3.5; o_m[-50:] *= 3.5; h_m[-50:] *= 4.0; l_m[-50:] *= 0.2; v_m[-50:] *= 50.0; sp_m[-50:] *= 10.0; cv_m[-50:] *= -5.0
    pert = seq_eng.build_universal_16f(ts, o_m, h_m, l_m, c_m, v_m, horizon=5, cost_atr=0.0, real_spread=sp_m, real_tick_cvd=cv_m)

    k_cmp = min(len(full["X"]), len(pert["X"])) - 60
    diff_x = float(np.max(np.abs(full["X"][:k_cmp] - pert["X"][:k_cmp])))
    diff_s = float(np.max(np.abs(full["seq"][:k_cmp] - pert["seq"][:k_cmp])))
    # Also verify all 16 features are unique (no duplicate columns!)
    col_dups = any(float(np.max(np.abs(full["X"][:, a] - full["X"][:, b]))) < 1e-7 for a in range(16) for b in range(a + 1, 16))
    max_diff = max(diff_x, diff_s)
    return (max_diff == 0.0 and not col_dups), max_diff


def test_constant_and_conditional_neutrality() -> tuple[bool, dict]:
    rep_p = ROOT / "build" / "tradebench_v1" / "tradebench_v1_report.json"
    if not rep_p.exists():
        return False, {"error": "Missing build/tradebench_v1/tradebench_v1_report.json"}
    rep = json.loads(rep_p.read_text(encoding="utf-8"))
    aud = rep.get("constant_baselines_audit", {})
    if not aud:
        return False, {"error": "Missing constant_baselines_audit block"}
    # Global constant exit buttons must be <= +1.0R; hindsight conditional lookup pi(side, cur_r)
    # across 6 zero-peeking cells must be <= +5.0R (< +0.0625R/trade, below finite-sample RW noise ~7.2R).
    ex_vals = [
        float(aud.get("exits_always_exit_now_alpha_r", 99.0)),
        float(aud.get("exits_always_hold_alpha_r", 99.0)),
        float(aud.get("exits_always_partial_alpha_r", 99.0)),
    ]
    cond_best = float(aud.get("exits_best_conditional_side_curr_r", 99.0))
    ok = all(v <= 1.0 for v in ex_vals) and (cond_best <= 5.0)
    return ok, aud


def compute_checksums() -> tuple[bool, dict[str, str]]:
    required = [
        "tools/train_nexus_v92_30yr_gpu.py",
        "tools/tradebench/gauntlet_v1.py",
        "tools/tradebench/score_v1.py",
        "tools/tradebench/eval_talyon_v1.py",
        "tools/tradebench/live_recent_ticks_v1.py",
        "tools/tradebench/score_live66_v1.py",
        "tools/tradebench/margin_and_broker_stress_v1.py",
        "tools/tradebench/verify_open_weights.py",
        "tools/tradebench/live_forward_commit.py",
        "tools/tradebench/audit_integrity.py",
        "docs/TALYON_TRADEBENCH_V1_SPEC.md",
        "docs/releases/tradebench_v1_sequential_report.json",
        "docs/releases/tradebench_v1_live_nov2026_report.json",
        "docs/releases/tradebench_v1_gauntlet_report.json",
        "docs/releases/tradebench_v1_live63_leaderboard.json",
        "docs/releases/tradebench_v1_wf6yr_report.json",
        "docs/releases/tradebench_v1_margin_stress_report.json",
        "docs/releases/qwen3_4b_live63.json",
        "docs/releases/live_forward_ledger.jsonl",
        "build/tradebench_v1/tradebench_v1_pack.json",
        "build/tradebench_v1/live_recent_pack.json",
        "data/models/nexus_v92_30yr_edge.safetensors",
        "data/models/nexus_v92_30yr_edge.gguf",
        "data/models/nexus_v92_30yr_edge.onnx",
        "data/models/nexus_v92_daily_edge.safetensors",
        "data/models/nexus_v92_daily_edge.gguf",
        "data/models/nexus_v92_daily_edge.onnx",
        "web/public/models/trade_lm.json",
    ]
    out: dict[str, str] = {}
    missing: list[str] = []
    for rel in required:
        p = ROOT / rel
        if p.exists():
            out[rel] = hashlib.sha256(p.read_bytes()).hexdigest()
        else:
            missing.append(rel)
    if missing:
        print(f"  [FAIL] Missing required files for SHA-256 manifest: {missing}")
        return False, out
    return True, out


def main() -> None:
    print("=== Talyon-TradeBench v1.0 — Strict Integrity & Zero-Leakage Audit ===")
    c_ok, c_diff = test_future_truncation_causality()
    print(f"  [1] Future-Truncation Causality & 16 Unique Features : {'PASS' if c_ok else 'FAIL'} (max_diff={c_diff:.2e})")

    w_ok = vow.verify_edge_formats(require_all_formats=True)
    print(f"  [2] Standalone Open-Weight Parity & Non-Degeneracy   : {'PASS' if w_ok else 'FAIL'}")

    b_ok, b_aud = test_constant_and_conditional_neutrality()
    print(f"  [3] Global & Conditional (side, cur_r) Neutrality    : {'PASS' if b_ok else 'FAIL'} ({b_aud})")

    s_ok, shas = compute_checksums()
    OUT_SHA.parent.mkdir(parents=True, exist_ok=True)
    OUT_SHA.write_text(json.dumps({
        "benchmark": "Talyon-TradeBench v1.0",
        "generated_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "causal_invariance_max_diff": c_diff,
        "constant_button_audit": b_aud,
        "sha256_manifest": shas,
    }, indent=2), encoding="utf-8")
    print(f"  [4] SHA-256 Reproducibility Manifest ({len(shas)} files) : {'PASS' if s_ok else 'FAIL'} -> {OUT_SHA}")

    if not (c_ok and w_ok and b_ok and s_ok):
        sys.exit(1)
    print("TRADEBENCH_V1_INTEGRITY_PASS=1")


if __name__ == "__main__":
    main()
