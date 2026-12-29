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

import calendar
import hashlib
import json
import pathlib
import subprocess
import sys
import time

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import live_recent_ticks_v1 as lrt  # noqa: E402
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


def test_snapshots_match_chart() -> tuple[bool, dict[str, float]]:
    """Every blind pack: the last chart move must agree with the number labelled as the last-bar return.
    v1.0-v1.1 passed every other check while eight labels named the wrong feature."""
    v1, wf = ROOT / "build" / "tradebench_v1", ROOT / "build" / "tradebench_wf6yr"
    packs = {"track2": [v1 / "live_recent_pack.json"], "track3": [v1 / "tradebench_v1_pack.json"],
             "track3d": [v1 / "extended_pack.json"], "track4": [wf / f"wf_pack_{y}.json" for y in range(2021, 2027)]}
    out = {}
    for name, paths in packs.items():
        snaps = [it["snap"] for q in paths for it in json.loads(q.read_text(encoding="utf-8"))["items"] if "snap" in it]
        tape = np.array([x["tape6"] for x in snaps])
        out[name] = round(float(np.corrcoef(tape[:, -1] / tape[:, -2] - 1.0, [x["z"]["r1"] for x in snaps])[0, 1]), 4)
    return all(v > 0.98 for v in out.values()), out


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


def test_daily_marks_and_closing_quotes() -> tuple[bool, dict[str, float]]:
    """The daily series must follow the open trade's value at each close (v1.0-v1.2 spread the result evenly), and a
    timed exit must pay the real closing quote."""
    n, hz, day = 130, 5, 86400
    ts = np.arange(n, dtype=np.int64) * day + 1609459200
    c = 100.0 + np.sin(np.arange(n) * 1.7) * 0.3
    o = np.r_[c[0], c[:-1]]
    h, l = np.maximum(o, c) + 1.0, np.minimum(o, c) - 1.0
    half = np.full(n, 0.05)
    half_close = np.full(n, 0.40)  # the quote is much wider at the close than on average
    ba = (o - half, o + half, h - half, l - half, h + half, l + half, c - half_close, c + half_close)
    d = seq_eng.build_universal_16f(ts, o, h, l, c, np.full(n, 100.0), horizon=hz, cost_atr=0.0, real_spread=2 * half, bid_ask_ohlc=ba)
    tr = np.r_[h[0] - l[0], np.maximum(h[1:], c[:-1]) - np.minimum(l[1:], c[:-1])]
    i = 80
    risk, fill = 1.25 * tr[i - 13 : i + 1].mean(), o[i + 1] + half[0]
    want = (c[i + hz] - half_close[0] - fill) / risk
    acts = np.zeros(len(d["ts"]), dtype=np.int32)
    acts[i - 60] = 1
    _, ds, days = seq_eng.simulate_sequential_portfolio({"X": (acts, d, np.arange(len(acts)))})
    marks = np.r_[(c[i + 1 : i + hz] - fill) / risk, want]
    first = days.index(int(ts[i + 1]) // day)
    err_exit = abs(float(d["lr1"][i - 60]) - want)
    err_mark = float(np.max(np.abs(ds[first : first + hz] - np.diff(marks, prepend=0.0))))
    short = seq_eng.exact_deflated_sharpe(np.arange(13.0), 0.01, 25)
    return err_exit < 1e-5 and err_mark < 1e-5 and short is None, {"exit_err": err_exit, "daily_mark_err": err_mark}


def test_model_inputs_same_in_training_and_scoring() -> tuple[bool, dict[str, float]]:
    """Edge folds must train on the snapshot features, and Dory must be scored on the sequence it was trained on."""
    import train_dory_nexus_v10_heavy_gpu as dory
    import train_pre2024_and_wf_edge as wf
    from snapshots import Snapshots, load_bars

    tr = wf._load_h1_from_m1_f64("AUDUSD")
    q = load_bars("AUDUSD", 60)
    full, pos = Snapshots().get("AUDUSD", "h1")
    idx = np.linspace(100, len(tr["ts"]) - 100, 500).astype(int)
    rows = [pos[int(tr["ts"][i])] for i in idx]
    edge = float(np.max(np.abs(tr["X"][idx] - full["X"][rows])))
    prev_c = np.r_[q["c"][0], q["c"][:-1]]
    rng = np.maximum(q["h"], prev_c) - np.minimum(q["l"], prev_c)
    atr = np.convolve(rng, np.ones(14) / 14.0, mode="full")[: len(rng)]
    seq = dory.build_tape6_from_closes(q["c"], atr)[60:]
    got = np.array([dory.tape6_list_to_seq4(lrt._build_blind_snap_16f(full, r)["tape6"]) for r in rows])
    corr = float(np.corrcoef(got[:, :, 0].ravel(), seq[rows][:, :, 0].ravel())[0, 1])
    core = {s for s, _, unseen in (*lrt.HISTDATA_MARKETS, *lrt.BINANCE_MARKETS) if not unseen}
    stale = [p.name for p in (ROOT / "tools").rglob("*.py") if p != pathlib.Path(__file__).resolve()
             and '__tick_cvd" in lz.files' in p.read_text(encoding="utf-8")]
    ok = edge == 0.0 and corr > 0.98 and dory.CORE_8_LIVE == core and not stale
    return ok, {"edge_max_diff": edge, "dory_sequence_corr": round(corr, 4), "core_list_ok": dory.CORE_8_LIVE == core, "loaders_dropping_order_flow": stale}


def test_broker_rules() -> tuple[bool, dict[str, float]]:
    """Seven nights of swap a week, none at the weekend, and the ESMA/FCA leverage caps."""
    import broker_specs as bs
    import margin_and_broker_stress_v1 as mbs

    monday = 1793577600 + 86400 - (1793577600 % 86400)
    while time.gmtime(monday).tm_wday != 0:
        monday += 86400
    noon = monday + 12 * 3600
    week = mbs._rollover_nights_crossed(noon, noon + 7 * 86400, "fx")
    weekend = mbs._rollover_nights_crossed(noon + 5 * 86400, noon + 7 * 86400, "index")
    major = {"USD", "EUR", "JPY", "GBP", "CAD", "CHF"}
    bad = []
    for sym, s in bs.BROKER_SPECS.items():
        cap = 2.0 if s["asset"] == "crypto" else 30.0 if s["asset"] == "fx" and {sym[:3], sym[3:]} <= major else 20.0
        if s["esma_lev"] != cap:
            bad.append(sym)
    return week == 7.0 and weekend == 0.0 and not bad, {"nights_per_week": week, "weekend_nights": weekend, "wrong_leverage": bad}


def test_ledger_append_only() -> tuple[bool, dict[str, int]]:
    """Hash chain intact, and every committed version of the ledger is a prefix of the current one."""
    rel = "docs/releases/live_forward_ledger.jsonl"
    norm = lambda b: [x for x in b.decode("utf-8").replace("\r\n", "\n").split("\n") if x.strip()]
    now, prev, ok = norm((ROOT / rel).read_bytes()), "GENESIS", True
    for line in now:
        rec = json.loads(line)
        claimed = rec.pop("commitment_sha256")
        body = json.dumps(rec, sort_keys=True, separators=(",", ":")).encode("utf-8")
        committed = calendar.timegm(time.strptime(rec["committed_utc"], "%Y-%m-%dT%H:%M:%SZ"))
        first_exit = min(p["bar_close_ts"] for p in rec["predictions"]) + 900
        ok &= hashlib.sha256(body).hexdigest() == claimed and rec["prev_commitment_sha256"] == prev and committed < first_exit
        prev = claimed
    git = lambda *a: subprocess.run(["git", *a], cwd=ROOT, capture_output=True)
    revs = git("log", "--format=%H", "--", rel).stdout.decode().split()
    ok &= all(norm(git("show", f"{r}:{rel}").stdout) == now[: len(norm(git("show", f"{r}:{rel}").stdout))] for r in revs)
    return ok and bool(revs), {"entries": len(now), "committed_versions": len(revs)}


def test_public_json_matches_reports() -> tuple[bool, dict[str, bool]]:
    import publish_web_benchmarks as pwb

    rel = ROOT / "docs" / "releases"
    load = lambda p: json.loads(p.read_text(encoding="utf-8"))
    web = load(ROOT / "web" / "public" / "benchmarks" / "tradebench_public.json")
    ticks = sum(t["raw_ticks_aggregated"] for t in load(rel / "talyon_30yr_manifest.json")["dukascopy_tick_summary"])
    seq_expected = load(rel / "tradebench_v1_sequential_report.json")
    for tk in ("track_1a_daily_45markets", "track_1b_tick_fx_h1"):
        if "oos_2021_2026" in seq_expected.get(tk, {}):
            pwb.enrich_seq_window(seq_expected[tk]["oos_2021_2026"], 6.0)
        if "locked_holdout_2024_2026" in seq_expected.get(tk, {}):
            pwb.enrich_seq_window(seq_expected[tk]["locked_holdout_2024_2026"], 3.0)
    live_expected = load(rel / "tradebench_v1_live_nov2026_report.json")
    pwb.enrich_live_tape(live_expected["full_tape_sequential"])
    wf = load(rel / "tradebench_v1_wf6yr_report.json")
    margin = load(rel / "tradebench_v1_margin_stress_report.json")["wf6yr_account_modes"]
    res = {
        "raw_ticks": web["manifest_30yr"]["total_raw_ticks"] == ticks,
        "track1": web["track1_sequential"] == seq_expected,
        "track2": web["track2_live_nov2026"]["full_tape_sequential"] == live_expected["full_tape_sequential"],
        "track2_63": web["track2_live_nov2026"]["blind_63_rows"] == load(rel / "tradebench_v1_live63_leaderboard.json")["rows"],
        "track3": web["track3_gauntlet_224"]["rows_ranked_by_entries_1x"] == load(rel / "tradebench_v1_gauntlet_report.json")["rows_ranked_by_entries_1x"],
        "track3d": web["track3d_extended_600"] == load(rel / "tradebench_v1_extended600_report.json"),
        "track4": web["track4_wf6yr"]["rows"] == wf["rows"],
        "track6": all([r["guard_on_5k_roi"] for r in m["rows"]] == [r["guard_on"]["std_5000"]["gross_roi_pct"] for r in margin[m["id"]]["rows"]]
                      for m in web["track6_broker_modes"]),
        "correction": web["correction"] == load(rel / "tradebench_v1_2_correction.json"),
    }
    return all(res.values()), {k: v for k, v in res.items() if not v}


def test_v14_regimes_and_no_stale_web_claims() -> tuple[bool, dict]:
    """Verify causal regime accounting sums cleanly to track totals AND benchmarks.tsx has zero stale v1.1 claims."""
    rel = ROOT / "docs" / "releases"
    load = lambda p: json.loads(p.read_text(encoding="utf-8"))
    issues: list[str] = []

    checks = [
        ("track2_63", [r["all_63_items"] for r in load(rel / "tradebench_v1_live63_leaderboard.json")["rows"]], 63, "trades", "net_r_1x"),
        ("track3a", load(rel / "tradebench_v1_gauntlet_report.json")["rows_ranked_by_entries_1x"], 120, "entries_taken", "entry_net_r_1x"),
        ("track3d", load(rel / "tradebench_v1_extended600_report.json")["rows"], 600, "trades", "net_r_1x"),
        ("track4", load(rel / "tradebench_v1_wf6yr_report.json")["rows"], 300, "trades", "net_r_1x"),
    ]
    for tag, rows, expected_bars, tr_key, nr_key in checks:
        for r in rows:
            regs = r.get("regimes", {})
            if set(regs.keys()) != {"bull", "bear", "chop", "high_vol"}:
                issues.append(f"{tag}:missing_regimes")
                break
            b_sum = sum(int(v["bars"]) for v in regs.values())
            t_sum = sum(int(v["trades"]) for v in regs.values())
            r_sum = sum(float(v["net_r_1x"]) for v in regs.values())
            if b_sum != expected_bars or t_sum != int(r[tr_key]) or abs(r_sum - float(r[nr_key])) > 0.08:
                issues.append(f"{tag}:regime_sum_mismatch(b={b_sum}/{expected_bars},t={t_sum}/{r[tr_key]},r={r_sum:.2f}/{r[nr_key]})")
                break

    tsx_text = (ROOT / "web" / "src" / "pages" / "benchmarks.tsx").read_text(encoding="utf-8")
    stale_tokens = ["v1.1.0", "GEMINI 4 CARBON #1", "3A: Helium", "Talyon Pre-24: -5.29R", "+10.01R 1× / +9.46R 2×"]
    found_stale = [tok for tok in stale_tokens if tok in tsx_text]
    if found_stale:
        issues.append(f"stale_tsx_claims:{found_stale}")
    return not issues, {"issues": issues}


def compute_checksums() -> tuple[bool, dict[str, str]]:
    required = [
        "tools/train_nexus_v92_30yr_gpu.py",
        "tools/tradebench/broker_specs.py",
        "tools/tradebench/metrics_v14.py",
        "tools/tradebench/publish_web_benchmarks.py",
        "tools/tradebench/cloud_costing.py",
        "tools/tradebench/gauntlet_v1.py",
        "tools/tradebench/snapshots.py",
        "tools/train_dory_nexus_v10_heavy_gpu.py",
        "docs/releases/tradebench_v1_2_correction.json",
        "tools/tradebench/run_claude_blind.py",
        "tools/tradebench/score_extended.py",
        "docs/releases/tradebench_v1_extended600_report.json",
        "build/tradebench_v1/extended_pack.json",
        "tools/tradebench/score_v1.py",
        "tools/tradebench/eval_talyon_v1.py",
        "tools/tradebench/live_recent_ticks_v1.py",
        "tools/tradebench/eval_talyon_live63.py",
        "tools/tradebench/score_live66_v1.py",
        "tools/tradebench/eval_talyon_wf6yr.py",
        "tools/tradebench/wf_6yr_llm_pack.py",
        "tools/tradebench/train_pre2024_and_wf_edge.py",
        "tools/tradebench/score_wf6yr.py",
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
        "build/tradebench/rust_perf_bench.json",
        "build/tradebench/cloud_costing_report.json",
        "build/tradebench_v1/tradebench_v1_pack.json",
        "build/tradebench_v1/live_recent_pack.json",
        "build/tradebench_wf6yr/wf_pack_2021.json",
        "build/tradebench_wf6yr/wf_pack_2022.json",
        "build/tradebench_wf6yr/wf_pack_2023.json",
        "build/tradebench_wf6yr/wf_pack_2024.json",
        "build/tradebench_wf6yr/wf_pack_2025.json",
        "build/tradebench_wf6yr/wf_pack_2026.json",
        "data/models/nexus_v92_pre2024_edge.safetensors",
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

    n_ok, n_corr = test_snapshots_match_chart()
    print(f"  [3b] Snapshot numbers match the chart (r1 correlation)  : {'PASS' if n_ok else 'FAIL'} ({n_corr})")

    extra = [("3c", "Daily marks and closing quotes", test_daily_marks_and_closing_quotes),
             ("3d", "Same model inputs in training and scoring", test_model_inputs_same_in_training_and_scoring),
             ("3e", "Swap nights and leverage caps", test_broker_rules),
             ("3f", "Forward ledger is append-only", test_ledger_append_only),
             ("3g", "Public JSON matches the reports", test_public_json_matches_reports),
             ("3h", "v1.4 regime accounting & zero stale web claims", test_v14_regimes_and_no_stale_web_claims)]
    x_ok = True
    for tag, label, fn in extra:
        good, info = fn()
        x_ok &= good
        print(f"  [{tag}] {label:<50}: {'PASS' if good else 'FAIL'} ({info})")

    s_ok, shas = compute_checksums()
    OUT_SHA.parent.mkdir(parents=True, exist_ok=True)
    OUT_SHA.write_text(json.dumps({
        "benchmark": "Talyon-TradeBench v1.4",
        "generated_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "causal_invariance_max_diff": c_diff,
        "constant_button_audit": b_aud,
        "sha256_manifest": shas,
    }, indent=2), encoding="utf-8")
    print(f"  [4] SHA-256 Reproducibility Manifest ({len(shas)} files) : {'PASS' if s_ok else 'FAIL'} -> {OUT_SHA}")

    if not (c_ok and w_ok and b_ok and n_ok and x_ok and s_ok):
        sys.exit(1)
    print("TRADEBENCH_V1_INTEGRITY_PASS=1")


if __name__ == "__main__":
    main()
