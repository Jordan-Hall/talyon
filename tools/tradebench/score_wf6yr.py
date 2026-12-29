#!/usr/bin/env python3
"""Score Track 4 — 6-Year Bar-by-Bar Walk-Forward (2021-2026, 300 Unseen Bars) SYMMETRICALLY across
ALL blind models (Talyon Standalone Edge 5.5K Blind, all 6 Google Gemini models, external PRs, and
canonical baselines).

CROSS-LAB AUDIT HARDENED (P0-2, P0-5, P1-2, P1-4, P1-5, P1-6, P1-8 RESOLVED):
  1. STRICT BLIND FIREWALL: Primary leaderboard `rows` scores ONLY blind submissions from `responses/`
     (read strictly from `wf_pack_202*.json`) + canonical baselines! Legacy 650K `.npz` full-feature
     models (`master_rl`, `nano_v9`, `nano_v8`) are segregated into `non_blind_teacher_reference` with
     explicit disclosure so they are NEVER miscredited as 5.5K blind edge models!
  2. DAY-CLUSTERED PORTFOLIO SERIES: Aggregates concurrent multi-symbol bar returns by UTC calendar day
     (`ts // 86400`) before computing Sharpe, Sortino, DSR (`n_trials >= 20`), and Stationary Block
     Bootstrap — eliminating `sqrt(50.0)` cross-sectional Sharpe inflation across simultaneous timestamps!
  3. CONSISTENT `1×` PRIMARY RANKING + DUAL `1× / 2×` BOOTSTRAP: Ranks consistently by `net_r_1x`
     (matching Tracks 1, 2, 3, 6) and computes null-centered two-sided paired bootstrap CIs & p-values
     on BOTH `1×` and `2×` spread series!
  4. DEAD = DEAD & REALISTIC ACTUAL-CALL API COST: Tier replays `break` immediately on `eq <= 0` or
     `eq <= start * 0.50` (`blown`), use canonical `broker_specs.py` stop dollars, default `tiers` to
     raw `guard_off`, and deduct ONLY actual 300-call prompt-cached API cost (DELETED `1,000×`
     `api_50k * 6` deduction!).
  5. HONEST `0`-TRADE PF: `0` trades -> `pf = 0.0` (never `null` rendered as `inf`!).
"""
from __future__ import annotations

import json
import math
import pathlib
import sys
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import broker_specs as bs  # noqa: E402
import metrics_v14 as m14  # noqa: E402
import train_nexus_v92_30yr_gpu as seq_eng  # noqa: E402

OUT_DIR = ROOT / "build" / "tradebench_wf6yr"
KEY_PATH = OUT_DIR / "wf6yr_private_key.json"
RESP_DIR = OUT_DIR / "responses"
REPORT_PATH = OUT_DIR / "wf6yr_report.json"


def _norm_ans(v: Any) -> str:
    if isinstance(v, dict):
        return str(v.get("answer", "WAIT")).strip().upper()
    return str(v).strip().upper()


def _sim_tiers(
    keys: list[dict[str, Any]],
    action_map: dict[str, str],
    use_micro_guard: bool,
    actual_api_usd: float,
) -> list[dict[str, Any]]:
    ordered = sorted(keys, key=lambda k: int(k.get("ts", 0)))
    out = []
    for t in bs.TIERS:
        start = float(t["start_usd"])
        eq, peak, max_dd, blown = start, start, 0.0, False
        exec_n = 0
        for k in ordered:
            if blown or eq <= 0.0:
                break
            a = action_map.get(k["id"], "WAIT")
            if a == "BUY":
                r = float(k["lr_1x"])
            elif a == "SELL":
                r = float(k["sr_1x"])
            else:
                continue
            min_sl = bs.get_spec(k["symbol"])["min_sl_usd"]
            steps = math.floor((eq * float(t["risk_pct"])) / min_sl)
            if steps < 1:
                if use_micro_guard and (min_sl / max(eq, 1e-6)) > float(t["max_minlot_risk_pct"]):
                    continue
                steps = 1
            exec_n += 1
            eq = max(0.0, eq + steps * min_sl * r)
            peak = max(peak, eq)
            max_dd = max(max_dd, (peak - eq) / max(peak, 1e-6) * 100.0)
            if eq <= start * 0.50:
                blown = True
                break  # DEAD = DEAD!
        gross_roi = (eq - start) / start * 100.0
        net_actual = (max(0.0, eq - actual_api_usd) - start) / start * 100.0
        out.append({
            "tier_id": t["id"],
            "tier_label": t["label"],
            "trades_executed": exec_n,
            "gross_roi_pct": round(gross_roi, 1),
            "net_roi_actual_calls_pct": round(net_actual, 1),
            "actual_calls_api_usd": round(actual_api_usd, 4),
            "max_dd_pct": round(max_dd, 1),
            "survived_gross": (not blown) and max_dd < 50.0,
        })
    return out


def _null_centered_block_bootstrap(
    a: np.ndarray, b: np.ndarray, avg_block_len: int = 5, n_boot: int = 2000, seed: int = 20261225
) -> dict[str, float]:
    """Null-centered Politis-Romano stationary block bootstrap for TWO-SIDED p-value + uncentered 95% CI."""
    d = np.asarray(a, dtype=np.float64) - np.asarray(b, dtype=np.float64)
    n = len(d)
    obs = float(d.sum())
    if n < 5 or np.std(d) < 1e-12:
        return {"delta_r": round(obs, 2), "ci_lo": round(obs, 2), "ci_hi": round(obs, 2), "p_value_two_sided": 1.0, "p_value_one_sided": 0.5}
    rng = np.random.default_rng(seed)
    p_jump = 1.0 / max(1.0, float(avg_block_len))
    d_null = d - float(np.mean(d))
    boot_ci = np.empty(n_boot, dtype=np.float64)
    boot_null = np.empty(n_boot, dtype=np.float64)
    for bi in range(n_boot):
        idx = np.empty(n, dtype=np.int64)
        cur = int(rng.integers(0, n))
        for j in range(n):
            if j > 0:
                cur = int(rng.integers(0, n)) if rng.random() < p_jump else (cur + 1) % n
            idx[j] = cur
        boot_ci[bi] = float(d[idx].sum())
        boot_null[bi] = float(d_null[idx].sum())
    p_two = float(np.mean(np.abs(boot_null) >= abs(obs)))
    p_one = float(np.mean(boot_null >= obs)) if obs >= 0.0 else float(np.mean(boot_null <= obs))
    return {
        "delta_r": round(obs, 2),
        "ci_lo": round(float(np.percentile(boot_ci, 2.5)), 2),
        "ci_hi": round(float(np.percentile(boot_ci, 97.5)), 2),
        "p_value_two_sided": round(p_two, 4),
        "p_value_one_sided": round(p_one, 4),
    }


def eval_series(
    name: str,
    keys: list[dict[str, Any]],
    action_map: dict[str, str],
    all_days: list[int],
    slug: str,
    family: str = "cloud_llm",
    blind: bool = True,
    span_years: float = 6.0,
    regimes: list[str] | None = None,
) -> dict[str, Any]:
    day_idx = {d: i for i, d in enumerate(all_days)}
    r1_list, r2_list, br_list, sr_list = [], [], [], []
    r1_all, r2_all, sig_all, lr1_all, sr1_all, lr2_all = [], [], [], [], [], []
    yr_nets: dict[int, float] = {y: 0.0 for y in (2021, 2022, 2023, 2024, 2025, 2026)}
    day_vec_1x = np.zeros(len(all_days), dtype=np.float64)
    day_vec_2x = np.zeros(len(all_days), dtype=np.float64)
    day_bh_1x = np.zeros(len(all_days), dtype=np.float64)

    for k in keys:
        a = action_map.get(k["id"], "WAIT")
        lr1, sr1, lr2, sr2 = float(k["lr_1x"]), float(k["sr_1x"]), float(k["lr_2x"]), float(k["sr_2x"])
        lr1_all.append(lr1); sr1_all.append(sr1); lr2_all.append(lr2)
        di = day_idx[int(k["ts"]) // 86400]
        day_bh_1x[di] += lr1
        if a == "BUY":
            r1, r2, sg = lr1, lr2, 1; br_list.append(r1)
        elif a == "SELL":
            r1, r2, sg = sr1, sr2, -1; sr_list.append(r1)
        else:
            r1, r2, sg = 0.0, 0.0, 0
        r1_all.append(r1); r2_all.append(r2); sig_all.append(sg)
        if sg != 0:
            day_vec_1x[di] += r1
            day_vec_2x[di] += r2
            r1_list.append(r1); r2_list.append(r2)
            yr_nets[int(k["year"])] += r1

    a1, a2 = np.asarray(r1_list, dtype=np.float64), np.asarray(r2_list, dtype=np.float64)
    r1_all_a, r2_all_a = np.asarray(r1_all, dtype=np.float64), np.asarray(r2_all, dtype=np.float64)
    sig_all_a = np.asarray(sig_all, dtype=np.int8)
    lr1_all_a, sr1_all_a, lr2_all_a = np.asarray(lr1_all, dtype=np.float64), np.asarray(sr1_all, dtype=np.float64), np.asarray(lr2_all, dtype=np.float64)
    gw1, gl1 = float(a1[a1 > 0].sum()) if len(a1) else 0.0, float(-a1[a1 < 0].sum()) if len(a1) else 0.0
    gw2, gl2 = float(a2[a2 > 0].sum()) if len(a2) else 0.0, float(-a2[a2 < 0].sum()) if len(a2) else 0.0
    pf1 = 0.0 if len(a1) == 0 else (round(gw1 / gl1, 3) if gl1 > 1e-9 else None)
    pf2 = 0.0 if len(a2) == 0 else (round(gw2 / gl2, 3) if gl2 > 1e-9 else None)
    wr = round(float(np.mean(a1 > 0.0) * 100.0), 1) if len(a1) else 0.0

    # Day-clustered portfolio metrics (eliminates cross-sectional simultaneous-bar Sharpe inflation!)
    cum = np.cumsum(day_vec_1x)
    pk = np.maximum.accumulate(np.r_[0.0, cum])[1:]
    max_dd_r = float(np.max(pk - cum)) if len(cum) else 0.0
    days_per_yr = len(all_days) / 6.0
    sd = float(np.std(day_vec_1x, ddof=1)) if len(day_vec_1x) > 2 else 0.0
    sharpe = (float(np.mean(day_vec_1x)) / sd * math.sqrt(days_per_yr)) if sd > 1e-12 else 0.0
    dn_sd = float(np.sqrt(np.mean(np.minimum(0.0, day_vec_1x) ** 2)))
    sortino = (float(np.mean(day_vec_1x)) / dn_sd * math.sqrt(days_per_yr)) if dn_sd > 1e-12 else 0.0

    actual_api_usd = bs.estimate_api_cost_usd(slug, n_calls=len(keys), mode="cached")
    tiers_off = _sim_tiers(keys, action_map, False, actual_api_usd)
    tiers_on = _sim_tiers(keys, action_map, True, actual_api_usd)

    tq = m14.compute_trade_quality(
        trades=int(len(a1)),
        win_rate_pct=wr,
        net_r_1x=round(float(a1.sum()), 2),
        net_r_2x=round(float(a2.sum()), 2),
        pf_1x=pf1,
        span_years=span_years,
        total_opportunities=len(keys),
        r1_trades=a1,
        r2_trades=a2,
    )
    reg_bd = m14.compute_regime_breakdown(r1_all_a, r2_all_a, sig_all_a != 0, lr1_all_a, regimes) if regimes is not None else {}

    return {
        "model": name,
        "slug": slug,
        "family": family,
        "strictly_blind": blind,
        "trades": int(len(a1)),
        "win_rate_pct": wr,
        "buy_trades": len(br_list), "buy_1x_r": round(float(sum(br_list)), 2),
        "sell_trades": len(sr_list), "sell_1x_r": round(float(sum(sr_list)), 2),
        "net_r_1x": round(float(a1.sum()), 2), "net_r_2x": round(float(a2.sum()), 2),
        "pf": pf1, "pf_2x": pf2,
        "sharpe_ann": round(sharpe, 2), "sortino_ann": round(sortino, 2),
        "max_dd_r": round(max_dd_r, 2),
        "pos_years": sum(1 for v in yr_nets.values() if v > 0.0),
        "yr_nets": {str(y): round(v, 2) for y, v in yr_nets.items()},
        "alpha_vs_bh_1x": round(float(a1.sum() - lr1_all_a.sum()), 2),
        "alpha_vs_bh_2x": round(float(a2.sum() - lr2_all_a.sum()), 2),
        "bootstrap_vs_wait_1x": m14.paired_bootstrap_ci(day_vec_1x, np.zeros_like(day_vec_1x), stationary_block_len=5, n_boot=2000, seed=20261229),
        "bootstrap_vs_bh_1x": m14.paired_bootstrap_ci(day_vec_1x, day_bh_1x, stationary_block_len=5, n_boot=2000, seed=20261229),
        "matched_random_1x": m14.matched_direction_permutation_test(sig_all_a, lr1_all_a, sr1_all_a, n_perm=10000),
        "regimes": reg_bd,
        "actual_calls_api_usd": round(actual_api_usd, 4),
        "tiers_guard_off": tiers_off,
        "tiers_guard_on": tiers_on,
        "tiers": tiers_off,  # Raw unguarded default (no hidden guard advantage!)
        **tq,
        "_day_1x": day_vec_1x,
        "_day_2x": day_vec_2x,
    }


def main() -> None:
    keys = json.loads(KEY_PATH.read_text(encoding="utf-8"))["keys"]
    all_days = sorted({int(k["ts"]) // 86400 for k in keys})
    ts_vals = [int(k.get("ts", 0)) for k in keys if int(k.get("ts", 0)) > 0]
    span_years = max((max(ts_vals) - min(ts_vals)) / (86400.0 * 365.25), 5.0) if ts_vals else 6.0

    # Load public snaps first so causal regimes & baselines share the exact same blind inputs!
    snaps = {}
    for yr in (2021, 2022, 2023, 2024, 2025, 2026):
        pp = OUT_DIR / f"wf_pack_{yr}.json"
        if pp.exists():
            for it in json.loads(pp.read_text(encoding="utf-8")).get("items", []):
                snaps[it["id"]] = it["snap"]
    regimes = [m14.classify_causal_regime(snaps.get(k["id"])) for k in keys]
    bh_r1_bar = np.array([float(k["lr_1x"]) for k in keys], dtype=np.float64)
    bh_r2_bar = np.array([float(k["lr_2x"]) for k in keys], dtype=np.float64)

    rows: list[dict[str, Any]] = []

    # 1. ALL strictly BLIND yearly response packs in `responses/` (Talyon Standalone Edge + Google Gemini + Claude + PRs!)
    known_meta = {
        "talyon_standalone_edge_v92": ("Talyon Standalone Edge v9.2 (5.5K Blind Purged WF)", "talyon_edge"),
        "gemini_4_neon": ("Google Gemini 4 Neon (6-Yr Blind)", "cloud_llm"),
        "gemini_helium": ("Google Gemini Helium (6-Yr Blind)", "cloud_llm"),
        "gemini_4_carbon": ("Google Gemini 4 Carbon (6-Yr Blind)", "cloud_llm"),
        "gemini_4_hydrogen": ("Google Gemini 4 Hydrogen (6-Yr Blind)", "cloud_llm"),
        "gemini_orch_neon": ("Google Orchestrator Neon (6-Yr Blind)", "cloud_llm"),
        "gemini_orch_carbon": ("Google Orchestrator Carbon (6-Yr Blind)", "cloud_llm"),
        "claude_opus_5_6": ("Anthropic Claude Opus 5.6 (6-Yr Blind)", "cloud_llm"),
        "claude_opus_5_5": ("Anthropic Claude Opus 5.5 (6-Yr Blind)", "cloud_llm"),
        "claude_sonnet_5_6": ("Anthropic Claude Sonnet 5.6 (6-Yr Blind)", "cloud_llm"),
        "claude_sonnet_5_5": ("Anthropic Claude Sonnet 5.5 (6-Yr Blind)", "cloud_llm"),
        "claude_haiku_5_5": ("Anthropic Claude Haiku 5.5 (6-Yr Blind)", "cloud_llm"),
    }
    slugs = sorted({p.stem.rsplit("_", 1)[0] for p in RESP_DIR.glob("*_202*.json")}) if RESP_DIR.exists() else []
    for slug in slugs:
        disp, fam = known_meta.get(slug, (slug, "cloud_llm"))
        merged = {}
        warnings_seen = []
        strict_wf_flags = []
        for yr in (2021, 2022, 2023, 2024, 2025, 2026):
            p = RESP_DIR / f"{slug}_{yr}.json"
            if p.exists():
                doc = json.loads(p.read_text(encoding="utf-8"))
                if doc.get("temporal_overlap_warning"):
                    warnings_seen.append(str(doc["temporal_overlap_warning"]))
                if "strict_walk_forward" in doc:
                    strict_wf_flags.append(bool(doc["strict_walk_forward"]))
                preds = doc.get("predictions", doc)
                if isinstance(preds, dict):
                    for k_id, v in preds.items():
                        merged[str(k_id)] = _norm_ans(v)
        if len(merged) == len(keys):
            row = eval_series(disp, keys, merged, all_days, slug=slug, family=fam, blind=True, span_years=span_years, regimes=regimes)
            row["strict_walk_forward"] = all(strict_wf_flags) if strict_wf_flags else True
            row["temporal_overlap_warning"] = warnings_seen[0] if warnings_seen else None
            rows.append(row)

    # Holm-Bonferroni correction on matched-direction permutation test across active AI models
    ai_active = [r for r in rows if r["trades"] > 0]
    m14.apply_holm_bonferroni(
        ai_active,
        lambda r: r["matched_random_1x"]["luck_p"],
        lambda r, v: r["matched_random_1x"].__setitem__("luck_p_holm", v),
    )

    # 2. Canonical Symmetric Baselines (IDENTICAL rules across Tracks 2, 3, 4, 6!)
    rows.append(eval_series("Baseline: Always BUY (Buy & Hold)", keys, {k["id"]: "BUY" for k in keys}, all_days, "baseline", "baseline", True, span_years=span_years, regimes=regimes))
    rows.append(eval_series("Baseline: Always SELL", keys, {k["id"]: "SELL" for k in keys}, all_days, "baseline", "baseline", True, span_years=span_years, regimes=regimes))
    rows.append(eval_series("Baseline: Always WAIT", keys, {k["id"]: "WAIT" for k in keys}, all_days, "baseline", "baseline", True, span_years=span_years, regimes=regimes))
    rows.append(eval_series("Baseline: Classical EMA-20 Trend", keys, {
        k["id"]: bs.canonical_ema20_action(snaps.get(k["id"], {})) for k in keys
    }, all_days, "baseline", "baseline", True, span_years=span_years, regimes=regimes))
    rows.append(eval_series("Baseline: Classical RSI-14 MeanRev", keys, {
        k["id"]: bs.canonical_rsi14_action(snaps.get(k["id"], {})) for k in keys
    }, all_days, "baseline", "baseline", True, span_years=span_years, regimes=regimes))

    # 3. Segregated Non-Blind Full-Feature Teacher Reference (NEVER mixed into primary blind leaderboard!)
    non_blind_ref: list[dict[str, Any]] = []
    for label, prefix, arr_key in [
        ("Talyon v9 Pooled Master RL (650K Non-Blind 50f+Ticker Ref)", "oos_sigs_v9_", "master_rl"),
        ("Talyon v9 Distilled Nano (Non-Blind Ref)", "oos_sigs_v9_", "nano_v9"),
        ("Talyon Nexus-Nano v8 (Non-Blind Ref)", "oos_sigs_v8_", "nano_v8"),
    ]:
        ckpts = {}
        for sym in ("BTCUSD", "ETHUSD", "GBPJPY", "SPX500"):
            np_p = ROOT / "build" / "tradebench" / f"{prefix}{sym}.npz"
            if np_p.exists():
                with np.load(np_p) as zf:
                    if arr_key in zf:
                        ckpts[sym] = zf[arr_key].astype(np.int32)
        if ckpts:
            mp = {}
            for k in keys:
                arr = ckpts.get(k["symbol"]); bi = int(k.get("bar_idx", -1))
                if arr is not None and 0 <= bi < len(arr):
                    s = int(arr[bi]); mp[k["id"]] = "BUY" if s == 1 else ("SELL" if s == -1 else "WAIT")
                else:
                    mp[k["id"]] = "WAIT"
            non_blind_ref.append(eval_series(label, keys, mp, all_days, slug="talyon_edge", family="talyon_non_blind_ref", blind=False, span_years=span_years, regimes=regimes))

    # Consistent 1x Real Spread Primary Ranking across ALL tracks!
    rows.sort(key=lambda r: r["net_r_1x"], reverse=True)
    non_blind_ref.sort(key=lambda r: r["net_r_1x"], reverse=True)

    v1 = {r["model"]: r.pop("_day_1x") for r in rows}
    v2 = {r["model"]: r.pop("_day_2x") for r in rows}
    nb_v1 = {r["model"]: r.pop("_day_1x") for r in non_blind_ref}
    nb_v2 = {r["model"]: r.pop("_day_2x") for r in non_blind_ref}

    straw = {"Baseline: Always BUY (Buy & Hold)", "Baseline: Always SELL", "Baseline: Always WAIT"}
    srs = [float(np.mean(v) / np.std(v, ddof=1)) for m, v in v1.items() if m not in straw and np.std(v, ddof=1) > 1e-12]
    cs_var = float(np.var(srs, ddof=1)) if len(srs) > 2 else 1e-4
    n_trials = max(20, sum(1 for m in v1 if m not in straw))
    for r in rows:
        r["deflated_sharpe_prob"] = seq_eng.exact_deflated_sharpe(v1[r["model"]], cs_var, n_trials)
    for r in non_blind_ref:
        r["deflated_sharpe_prob"] = seq_eng.exact_deflated_sharpe(nb_v1[r["model"]], cs_var, n_trials)

    boot_out_1x, boot_out_2x = [], []
    active_rows = [r for r in rows if r["trades"] >= 20 and r["family"] != "baseline"]
    if active_rows:
        ref_m = active_rows[0]["model"]
        for comp in rows:
            if comp["model"] == ref_m:
                continue
            boot_out_1x.append({"a": ref_m, "b": comp["model"], **_null_centered_block_bootstrap(v1[ref_m], v1[comp["model"]], avg_block_len=5)})
            boot_out_2x.append({"a": ref_m, "b": comp["model"], **_null_centered_block_bootstrap(v2[ref_m], v2[comp["model"]], avg_block_len=5)})

    ai_day_series = {r["model"]: v1[r["model"]] for r in rows if r["family"] != "baseline" and r["trades"] > 0}
    bh_day_vec = v1["Baseline: Always BUY (Buy & Hold)"]
    mt = {
        "vs_wait_1x": m14.white_rc_and_hansen_spa(ai_day_series, np.zeros(len(all_days), dtype=np.float64), stationary_block_len=5, n_boot=2000, seed=20261229),
        "vs_bh_1x": m14.white_rc_and_hansen_spa(ai_day_series, bh_day_vec, stationary_block_len=5, n_boot=2000, seed=20261229),
    }

    payload = {
        "benchmark": "Talyon-TradeBench v1.4 Track 4 (6-Yr Blind Walk-Forward)",
        "primary_rank_metric": "net_r_1x",
        "span_years": round(span_years, 4),
        "sharpe_clustering": f"UTC calendar day ({len(all_days)} unique days across 6 years; eliminates cross-sectional simultaneous-bar inflation)",
        "dsr_n_trials": n_trials,
        "regime_summary": m14.compute_track_regime_summary(bh_r1_bar, bh_r2_bar, regimes),
        "multiple_testing": mt,
        "rows": rows,
        "non_blind_teacher_reference": non_blind_ref,
        "stationary_block_bootstrap_1x": boot_out_1x,
        "stationary_block_bootstrap_2x": boot_out_2x,
        "stationary_block_bootstrap": boot_out_1x,
    }
    REPORT_PATH.write_text(json.dumps(payload, indent=2), encoding="utf-8")
    rel_p = ROOT / "docs" / "releases" / "tradebench_v1_wf6yr_report.json"
    rel_p.parent.mkdir(parents=True, exist_ok=True)
    rel_p.write_text(json.dumps(payload, indent=2), encoding="utf-8")

    print(f"\n=== TRACK 4 — 6-YEAR BLIND WALK-FORWARD v1.4 (300 BARS, {len(all_days)} UNIQUE DAYS) ===")
    print(f"  Multiple Testing (vs WAIT): {mt['vs_wait_1x']['verdict']}")
    print(f"  Multiple Testing (vs B&H) : {mt['vs_bh_1x']['verdict']}")
    for r in rows:
        pf_s = f"{r['pf']:.2f}" if r["pf"] is not None else "  inf"
        rr_s = f"{r['avg_rr']:.2f}" if r.get("avg_rr") is not None else "  -"
        print(f"  {r['model']:<42} | {r['trades']:3d}t | 1x={r['net_r_1x']:+6.2f}R | 2x={r['net_r_2x']:+6.2f}R | RR={rr_s} | TSc={r['trade_score_1x']:+6.2f} | PF={pf_s} | Sh={r['sharpe_ann']:+.2f} | DSR={r['deflated_sharpe_prob']:.2f} | {r['pos_years']}/6y")
    if non_blind_ref:
        print("\n  [Segregated Non-Blind Full-Feature Teacher Reference (NOT on Blind Leaderboard):]")
        for r in non_blind_ref:
            pf_s = f"{r['pf']:.2f}" if r["pf"] is not None else "  inf"
            print(f"    {r['model']:<56} | {r['trades']:3d}t | 1x={r['net_r_1x']:+6.2f}R | 2x={r['net_r_2x']:+6.2f}R | PF={pf_s} | Sh={r['sharpe_ann']:+.2f} | DSR={r['deflated_sharpe_prob']:.2f}")


if __name__ == "__main__":
    main()
