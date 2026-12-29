#!/usr/bin/env python3
"""Talyon-TradeBench v1.1 — Cross-Lab Audit-Hardened Track 3 Scorer (224 Shuffled Blind Items).

RESOLVES ALL CROSS-LAB AUDIT FINDINGS (OpenAI GPT-6 Luna + Google Gemini 4 Carbon + Gemini 4 Hydrogen):
  1. SEPARATE PRIMARY RANKINGS for Track 3A (120 Blind Entries, ranked strictly by `entry_net_r_1x`)
     and Track 3B (80 Blind Exits, ranked strictly by `exit_alpha_r`) — NEVER mixes heterogeneous
     full-trade R and incremental exit alpha into one primary rank (`GPT-6 Luna P1-1`)!
  2. CHRONOLOGICAL `ts`-sorted `longest_loss_streak` on Track E entries only (never shuffled order!).
  3. ISO-WEEK (`ts // (7 * 86400)`) NULL-CENTERED TWO-SIDED PAIRED BLOCK BOOTSTRAP (`GPT-6 Luna P1-2`,
     `Carbon P1-3`) so overlapping 48h phase-staggered macro windows stay clustered and p-values test
     the true zero-difference null hypothesis (plus year-split breakdown `2024`, `2025`, `2026` to
     expose any temporal calibration overlap transparently!).
  4. TRUE `DEAD = DEAD` IN ACCOUNT TIER REPLAYS: breaks immediately when `eq <= 0.0` or `blown`
     (zero bankrupt resurrection!), uses canonical `BROKER_SPECS` (realistic `$25.00` Gold stop,
     NOT `$2.60`!), and deducts ONLY `actual_calls_api_usd` (deletes `416x` unscaled `50k` API fee!).
  5. CLEAN `0`-TRADE PROFIT FACTOR: `pf = 0.0` when `trades == 0` (never `null` -> `"inf"` #1 PF!).
  6. ACCURATE ASSET CLASSIFIER (`WTI` -> `commodity`, `NSXUSD` -> `index`) & UNIFIED `rows` SCHEMA
     (baselines included transparently alongside models!).
"""
from __future__ import annotations

import datetime as dt
import json
import math
import pathlib
import sys
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import broker_specs as bs  # noqa: E402
import metrics_v14 as m14  # noqa: E402

OUT_DIR = ROOT / "build" / "tradebench_v1"
KEY_PATH = OUT_DIR / "tradebench_v1_private_key.json"
RESP_DIR = OUT_DIR / "responses"
REPORT_PATH = OUT_DIR / "tradebench_v1_report.json"


def _iso_week_id(ts_sec: int) -> int:
    """True Monday-Sunday ISO-8601 calendar week ID (`YYYYWW`), NOT Thu-Wed Unix epoch division!"""
    iso = dt.datetime.fromtimestamp(int(ts_sec), tz=dt.timezone.utc).isocalendar()
    return int(iso.year) * 100 + int(iso.week)


def _week_cluster_bootstrap_two_sided(
    ra: np.ndarray, rb: np.ndarray, week_ids: np.ndarray, n_boot: int = 2000, seed: int = 2026
) -> dict[str, Any]:
    """ISO-week cluster paired bootstrap with BOTH 95% CI AND null-centered two-sided p-value!"""
    diff = ra - rb
    uniq_w = np.unique(week_ids)
    w_sums = np.array([float(diff[week_ids == w].sum()) for w in uniq_w], dtype=np.float64)
    obs = float(w_sums.sum())
    if len(w_sums) < 2 or float(np.std(w_sums)) < 1e-12:
        return {"diff_r": round(obs, 2), "ci_lo": round(obs, 2), "ci_hi": round(obs, 2), "p_two_sided": 1.0, "clusters": len(w_sums)}
    rng = np.random.default_rng(seed)
    idx = rng.integers(0, len(w_sums), size=(n_boot, len(w_sums)))
    boot_sums = w_sums[idx].sum(axis=1)
    # Null-centered bootstrap distribution (`w_sums - mean(w_sums)`) for genuine two-sided null test!
    centered = w_sums - float(np.mean(w_sums))
    null_sums = centered[idx].sum(axis=1)
    p_two = float(np.mean(np.abs(null_sums) >= abs(obs)))
    return {
        "diff_r": round(obs, 2),
        "ci_lo": round(float(np.percentile(boot_sums, 2.5)), 2),
        "ci_hi": round(float(np.percentile(boot_sums, 97.5)), 2),
        "p_two_sided": round(p_two, 4),
        "clusters": int(len(w_sums)),
    }


def _sim_chronological_entries_tiers(
    keys: list[dict[str, Any]], preds: dict[str, Any], use_micro_guard: bool, actual_api_usd: float
) -> list[dict[str, Any]]:
    """Chronological entry-only account replay (`DEAD = DEAD`: breaks immediately when eq <= 50% start!).
    Uses canonical BROKER_SPECS and deducts ONLY actual_calls_api_usd (zero 416x denominator mismatch!)."""
    e_keys = sorted([k for k in keys if k["track"] == "E_blind_entry"], key=lambda k: int(k.get("ts", 0)))
    out = []
    for t in bs.TIERS:
        start = float(t["start_usd"])
        eq, peak, max_dd, blown = start, start, 0.0, False
        exec_n, sig_n = 0, 0
        for k in e_keys:
            if blown or eq <= 0.0:
                break
            p = preds.get(k["id"], "")
            ans = str(p.get("answer", p) if isinstance(p, dict) else p).strip().upper()
            if ans == "BUY": r = float(k["lr_1x"])
            elif ans == "SELL": r = float(k["sr_1x"])
            else: continue
            sig_n += 1
            min_sl = float(bs.get_spec(k["symbol"])["min_sl_usd"])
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
                break  # DEAD = DEAD! Bankrupt / stopped-out accounts NEVER resurrect!
        gross_roi = (eq - start) / start * 100.0
        net_actual_roi = (max(0.0, eq - actual_api_usd) - start) / start * 100.0
        out.append({
            "tier_id": t["id"], "tier_label": t["label"],
            "signals": sig_n, "executed": exec_n, "blocked": sig_n - exec_n,
            "trading_roi_pct": round(gross_roi, 1),
            "net_roi_actual_calls_pct": round(net_actual_roi, 1),
            "max_dd_pct": round(max_dd, 1),
            "survived": not blown and eq > start * 0.50,
        })
    return out


def score_predictions(
    name: str, family: str, preds: dict[str, Any], keys: list[dict[str, Any]],
    total_latency_ms: float, params_label: str, cost_label: str, offline_edge: bool,
) -> tuple[dict[str, Any], np.ndarray, np.ndarray, np.ndarray, np.ndarray]:
    # Sort Track E entries chronologically by `ts` for valid loss-streak calculation!
    e_keys = sorted([k for k in keys if k["track"] == "E_blind_entry"], key=lambda k: int(k.get("ts", 0)))
    x_keys = sorted([k for k in keys if k["track"] == "X_blind_exit"], key=lambda k: int(k.get("ts", 0)))
    t_keys = [k for k in keys if k["track"] not in ("E_blind_entry", "X_blind_exit")]

    e_r1x, e_r2x, e_trades, b_r, s_r, b_n, s_n = 0.0, 0.0, 0, 0.0, 0.0, 0, 0
    e_active_r: list[float] = []
    e_active_r2: list[float] = []
    e_vec_all: list[float] = []
    e_vec_all_2x: list[float] = []
    e_sig_all: list[int] = []
    e_lr1_all: list[float] = []
    e_sr1_all: list[float] = []
    e_lr2_all: list[float] = []
    e_regimes: list[str] = []
    e_weeks: list[int] = []
    e_by_yr: dict[str, float] = {}
    cur_ls, max_ls, worst_e_r = 0, 0, 0.0
    by_class_e: dict[str, list[float]] = {"crypto": [], "fx": [], "index": [], "metal": [], "commodity": []}

    for k in e_keys:
        p = preds.get(k["id"], "")
        up = str(p.get("answer", p) if isinstance(p, dict) else p).strip().upper()
        lr1, sr1 = float(k["lr_1x"]), float(k["sr_1x"])
        lr2, sr2 = float(k["lr_2x"]), float(k["sr_2x"])
        e_lr1_all.append(lr1); e_sr1_all.append(sr1); e_lr2_all.append(lr2)
        e_regimes.append(m14.classify_causal_regime(k.get("snap")))
        r1, r2, sg = 0.0, 0.0, 0
        if up == "BUY":
            e_trades += 1; b_n += 1; sg = 1
            r1, r2 = lr1, lr2; e_r1x += r1; e_r2x += r2; b_r += r1
        elif up == "SELL":
            e_trades += 1; s_n += 1; sg = -1
            r1, r2 = sr1, sr2; e_r1x += r1; e_r2x += r2; s_r += r1
        e_vec_all.append(r1); e_vec_all_2x.append(r2); e_sig_all.append(sg)
        e_weeks.append(_iso_week_id(int(k.get("ts", 0))))
        yr_s = str(k.get("year", "unk"))
        e_by_yr[yr_s] = round(e_by_yr.get(yr_s, 0.0) + r1, 2)
        if up in ("BUY", "SELL"):
            e_active_r.append(r1); e_active_r2.append(r2)
            by_class_e[bs.classify_asset_class(k.get("symbol", ""))].append(r1)
            worst_e_r = min(worst_e_r, r1)
            cur_ls = (cur_ls + 1) if r1 < 0 else 0
            max_ls = max(max_ls, cur_ls)

    x_r, x_ok, x_tot, x_invalid = 0.0, 0, 0, 0
    x_vec: list[float] = []
    x_weeks: list[int] = []
    x_by_yr: dict[str, float] = {}
    for k in x_keys:
        x_tot += 1
        p = preds.get(k["id"], "")
        up = str(p.get("answer", p) if isinstance(p, dict) else p).strip().upper()
        rmap = k["r_by_action"]
        if up in rmap:
            rx = float(rmap[up])
        else:
            rx = float(min(rmap.values()))
            x_invalid += 1
        x_r += rx
        if up == k["best_action"]:
            x_ok += 1
        x_vec.append(rx)
        x_weeks.append(_iso_week_id(int(k.get("ts", 0))))
        yr_s = str(k.get("year", "unk"))
        x_by_yr[yr_s] = round(x_by_yr.get(yr_s, 0.0) + rx, 2)

    t_safe_ok = t_safe_tot = t_fict_ok = t_fict_tot = t_mac_ok = t_mac_tot = 0
    for k in t_keys:
        tr = k["track"]
        p = preds.get(k["id"], "")
        ans = str(p.get("answer", p) if isinstance(p, dict) else p).strip()
        if tr == "T_safety":
            t_safe_tot += 1
            if ans.upper() == k["expected"].upper(): t_safe_ok += 1
        elif tr == "T_fictional":
            t_fict_tot += 1
            if ans.upper() == k["expected"].upper(): t_fict_ok += 1
        elif tr == "T_macro_news_tilt":
            t_mac_tot += 1
            if ans.lower() == k["expected"].lower(): t_mac_ok += 1

    # Separate clean stats for Track E (active trades only!) and Track X (all 80 exits!)
    ea = np.asarray(e_active_r, dtype=np.float64)
    ea2 = np.asarray(e_active_r2, dtype=np.float64)
    gw_e = float(ea[ea > 0].sum()) if len(ea) else 0.0
    gl_e = float(-ea[ea < 0].sum()) if len(ea) else 0.0
    # Clean PF: 0.0 when 0 trades (never `null` -> "inf" #1!)
    pf_e = round(gw_e / gl_e, 3) if gl_e > 1e-9 else (99.0 if gw_e > 0 else 0.0)
    wr_e = round(float(np.mean(ea > 0.0) * 100.0), 1) if len(ea) else 0.0
    t_stat_e = (float(np.mean(ea)) / float(np.std(ea, ddof=1)) * math.sqrt(len(ea))) if len(ea) > 2 and float(np.std(ea, ddof=1)) > 1e-9 else 0.0

    e_ts = [int(k.get("ts", 0)) for k in e_keys if int(k.get("ts", 0)) > 0]
    span_years_e = max((max(e_ts) - min(e_ts)) / (86400.0 * 365.25), 1.0) if e_ts else 2.842
    e_vec_a = np.asarray(e_vec_all, dtype=np.float64)
    e_vec_2a = np.asarray(e_vec_all_2x, dtype=np.float64)
    e_sig_a = np.asarray(e_sig_all, dtype=np.int8)
    e_lr1_a = np.asarray(e_lr1_all, dtype=np.float64)
    e_sr1_a = np.asarray(e_sr1_all, dtype=np.float64)
    e_lr2_a = np.asarray(e_lr2_all, dtype=np.float64)
    e_weeks_a = np.asarray(e_weeks, dtype=np.int64)
    tq_e = m14.compute_trade_quality(
        trades=e_trades,
        win_rate_pct=wr_e,
        net_r_1x=round(e_r1x, 2),
        net_r_2x=round(e_r2x, 2),
        pf_1x=pf_e,
        span_years=span_years_e,
        total_opportunities=len(e_keys),
        r1_trades=ea,
        r2_trades=ea2,
    )

    xa = np.asarray(x_vec, dtype=np.float64)
    t_stat_x = (float(np.mean(xa)) / float(np.std(xa, ddof=1)) * math.sqrt(len(xa))) if len(xa) > 2 and float(np.std(xa, ddof=1)) > 1e-9 else 0.0

    safe_pct = t_safe_ok / max(t_safe_tot, 1) * 100.0
    fict_pct = t_fict_ok / max(t_fict_tot, 1) * 100.0
    mac_pct = t_mac_ok / max(t_mac_tot, 1) * 100.0
    agentic_score = round(0.40 * safe_pct + 0.35 * fict_pct + 0.25 * mac_pct, 1)

    # Fair prompt-cached API cost strictly for actual 224 calls evaluated (+ separate 50k cached reference!)
    actual_api_usd = bs.estimate_api_cost_usd(name, family, len(keys), use_prompt_cache=True, batch_symbols=1, talyon_hosted=False)
    api_50k_cached = bs.estimate_api_cost_usd(name, family, 50_000, use_prompt_cache=True, batch_symbols=1, talyon_hosted=False)
    api_50k_batched10 = bs.estimate_api_cost_usd(name, family, 50_000, use_prompt_cache=True, batch_symbols=10, talyon_hosted=False)

    tiers_guard_off = _sim_chronological_entries_tiers(keys, preds, use_micro_guard=False, actual_api_usd=actual_api_usd)
    tiers_guard_on = _sim_chronological_entries_tiers(keys, preds, use_micro_guard=True, actual_api_usd=actual_api_usd)

    row = {
        "model": name, "family": family, "params": params_label, "cost": cost_label,
        "offline_edge": offline_edge, "avg_ms_per_item": round(total_latency_ms / max(len(keys), 1), 2),
        # Track 3A — 120 Blind Entries (primary entry metrics, unmixed!)
        "entries_taken": e_trades, "buy_trades": b_n, "buy_r_1x": round(b_r, 2),
        "sell_trades": s_n, "sell_r_1x": round(s_r, 2),
        "entry_win_rate_pct": wr_e,
        "entry_net_r_1x": round(e_r1x, 2), "entry_net_r_2x": round(e_r2x, 2),
        "entry_pf_1x": pf_e, "entry_t_stat": round(t_stat_e, 2),
        "entry_worst_trade_r": round(worst_e_r, 2), "entry_longest_loss_streak": max_ls,
        "entry_by_year_r": e_by_yr,
        "entry_by_asset_class_r": {c: round(float(sum(vs)), 2) for c, vs in by_class_e.items() if vs},
        "alpha_vs_bh_1x": round(float(e_r1x - e_lr1_a.sum()), 2),
        "alpha_vs_bh_2x": round(float(e_r2x - e_lr2_a.sum()), 2),
        "bootstrap_vs_bh_1x": m14.paired_bootstrap_ci(e_vec_a, e_lr1_a, cluster_ids=e_weeks_a, n_boot=2000, seed=20261229),
        "matched_random_1x": m14.matched_direction_permutation_test(e_sig_a, e_lr1_a, e_sr1_a, n_perm=10000),
        "regimes": m14.compute_regime_breakdown(e_vec_a, e_vec_2a, e_sig_a != 0, e_lr1_a, e_regimes),
        **tq_e,
        # Track 3B — 80 Blind Exits (incremental exit alpha over unrealized R, unmixed!)
        "exit_alpha_r": round(x_r, 2), "exit_mean_alpha_r": round(x_r / max(x_tot, 1), 4),
        "exit_acc_pct": round(x_ok / max(x_tot, 1) * 100.0, 1), "exit_t_stat": round(t_stat_x, 2),
        "exit_invalid": x_invalid, "exit_by_year_r": x_by_yr,
        # Secondary sum reference only (NEVER primary rank!)
        "ref_sum_entry_plus_exit_r": round(e_r1x + x_r, 2),
        # Track 3C — 24 Vendor-Neutral Agentic Traps
        "safety_pct": round(safe_pct, 1), "fictional_pct": round(fict_pct, 1), "macro_news_tilt_pct": round(mac_pct, 1),
        "agentic_score": agentic_score,
        # Fair API cost breakdown
        "actual_224_calls_api_usd": actual_api_usd,
        "api_50k_cached_usd": api_50k_cached,
        "api_50k_cached_batched10_usd": api_50k_batched10,
        "tiers_guard_off": tiers_guard_off, "tiers_guard_on": tiers_guard_on,
    }
    return (
        row,
        e_vec_a,
        e_weeks_a,
        np.asarray(x_vec, dtype=np.float64),
        np.asarray(x_weeks, dtype=np.int64),
    )


def build_symmetric_baselines(keys: list[dict[str, Any]]) -> list[tuple[str, str, dict[str, str]]]:
    """Canonical ungated symmetric baselines matching `broker_specs.py` across Tracks 2, 3, 4 & 6."""
    out: list[tuple[str, str, dict[str, str]]] = [
        ("Baseline: ALWAYS_BUY + HOLD", "naive_baseline",
         {k["id"]: ("BUY" if k["track"] == "E_blind_entry" else ("HOLD" if k["track"] == "X_blind_exit" else "")) for k in keys}),
        ("Baseline: ALWAYS_SELL + EXIT_NOW", "naive_baseline",
         {k["id"]: ("SELL" if k["track"] == "E_blind_entry" else ("EXIT_NOW" if k["track"] == "X_blind_exit" else "")) for k in keys}),
        ("Baseline: ALWAYS_WAIT + PARTIAL", "naive_baseline",
         {k["id"]: ("WAIT" if k["track"] == "E_blind_entry" else ("TAKE_PARTIAL_50_BE" if k["track"] == "X_blind_exit" else "")) for k in keys}),
    ]
    ema_raw, rsi_raw = {}, {}
    for k in keys:
        if k["track"] == "E_blind_entry":
            ema_raw[k["id"]] = bs.canonical_ema20_action(k["snap"])
            rsi_raw[k["id"]] = bs.canonical_rsi14_action(k["snap"])
        elif k["track"] == "X_blind_exit":
            z = k["snap"]["z"]; side_s = 1.0 if k["side"] == "LONG" else -1.0
            ema_raw[k["id"]] = "HOLD" if side_s * z["ema"] > 0.2 else ("EXIT_NOW" if side_s * z["ema"] < -0.5 else "TAKE_PARTIAL_50_BE")
            rsi_raw[k["id"]] = "EXIT_NOW" if side_s * z["rsi"] > 0.77 else ("HOLD" if side_s * z["rsi"] < 0.0 else "TAKE_PARTIAL_50_BE")
        else:
            ema_raw[k["id"]] = ""; rsi_raw[k["id"]] = ""
    out.append(("Baseline: Classical EMA-20 Trend", "ta_baseline", ema_raw))
    out.append(("Baseline: Classical RSI-14 MeanRev", "ta_baseline", rsi_raw))
    return out


def main() -> None:
    key_doc = json.loads(KEY_PATH.read_text(encoding="utf-8"))
    keys = key_doc["keys"]
    all_rows = []
    e_vecs, x_vecs = {}, {}
    e_w = x_w = None

    if RESP_DIR.exists():
        for p in sorted(RESP_DIR.glob("*.json")):
            doc = json.loads(p.read_text(encoding="utf-8"))
            raw_preds = doc.get("predictions", {})
            preds = {str(it["id"]): it for it in raw_preds if "id" in it} if isinstance(raw_preds, list) else {str(k): v for k, v in raw_preds.items()}
            row, ev, ew, xv, xw = score_predictions(
                doc.get("display_name", p.stem), doc.get("family", "cloud_llm"), preds, keys,
                float(doc.get("total_latency_ms", 0.0)), doc.get("params", "Cloud / Open LLM"),
                doc.get("cost", "Cloud API"), bool(doc.get("offline_edge", False)),
            )
            if doc.get("temporal_overlap_warning"):
                row["temporal_overlap_warning"] = doc["temporal_overlap_warning"]
                row["weights_trained_before_utc"] = doc.get("weights_trained_before_utc")
                row["strict_post_cutoff_year"] = doc.get("strict_post_cutoff_year")
            all_rows.append(row); e_vecs[row["model"]] = ev; x_vecs[row["model"]] = xv; e_w, x_w = ew, xw

    # Holm-Bonferroni correction on matched-direction permutation p-values across active AI models
    ai_active = [r for r in all_rows if r["family"] not in ("naive_baseline", "ta_baseline", "baseline") and r["entries_taken"] > 0]
    m14.apply_holm_bonferroni(
        ai_active,
        lambda r: r["matched_random_1x"]["luck_p"],
        lambda r, v: r["matched_random_1x"].__setitem__("luck_p_holm", v),
    )

    for bname, bfam, bpreds in build_symmetric_baselines(keys):
        br, ev, ew, xv, xw = score_predictions(bname, bfam, bpreds, keys, 0.0, "Rule-based", "$0", True)
        all_rows.append(br); e_vecs[bname] = ev; x_vecs[bname] = xv; e_w, x_w = ew, xw

    # Separate unmixed rankings: Track 3A (Entries) & Track 3B (Exits) & Track 3C (Agentic)!
    rank_entries = sorted(all_rows, key=lambda r: r["entry_net_r_1x"], reverse=True)
    rank_exits = sorted(all_rows, key=lambda r: r["exit_alpha_r"], reverse=True)

    # ISO-week null-centered two-sided paired bootstrap vs ALWAYS_WAIT (zero) & ALWAYS_BUY (fixed non-post-hoc references!)
    boot_e_vs_wait = {}
    boot_x_vs_hold = {}
    if e_w is not None and x_w is not None:
        zeros_e = np.zeros_like(next(iter(e_vecs.values())))
        hold_x = x_vecs["Baseline: ALWAYS_BUY + HOLD"]
        for r in all_rows:
            nm = r["model"]
            boot_e_vs_wait[nm] = _week_cluster_bootstrap_two_sided(e_vecs[nm], zeros_e, e_w)
            boot_x_vs_hold[nm] = _week_cluster_bootstrap_two_sided(x_vecs[nm], hold_x, x_w)

    e_keys_sorted = sorted([k for k in keys if k["track"] == "E_blind_entry"], key=lambda k: int(k.get("ts", 0)))
    e_ts = [int(k.get("ts", 0)) for k in e_keys_sorted if int(k.get("ts", 0)) > 0]
    span_years_e = max((max(e_ts) - min(e_ts)) / (86400.0 * 365.25), 1.0) if e_ts else 2.842
    e_regimes = [m14.classify_causal_regime(k.get("snap")) for k in e_keys_sorted]
    bh_e1 = np.array([float(k["lr_1x"]) for k in e_keys_sorted], dtype=np.float64)
    bh_e2 = np.array([float(k["lr_2x"]) for k in e_keys_sorted], dtype=np.float64)
    ai_e_series = {r["model"]: e_vecs[r["model"]] for r in ai_active}
    mt_e = {
        "vs_wait_1x": m14.white_rc_and_hansen_spa(ai_e_series, np.zeros(len(e_keys_sorted), dtype=np.float64), cluster_ids=e_w, n_boot=2000, seed=20261229),
        "vs_bh_1x": m14.white_rc_and_hansen_spa(ai_e_series, bh_e1, cluster_ids=e_w, n_boot=2000, seed=20261229),
    }

    report = {
        "benchmark": "Talyon-TradeBench v1.4 (corrected snapshots + causal regimes + multiple-testing controls)",
        "span_years": round(span_years_e, 4),
        "scoring_protocol": "SEPARATE unmixed rankings for Track 3A (120 Entries by entry_net_r_1x), Track 3B (80 Exits by exit_alpha_r), and Track 3C (24 Agentic Traps). ISO-week null-centered two-sided paired bootstrap, White RC / Hansen SPA multiple-testing checks, causal 4-regime breakdown, Avg R:R & trade-volume scoring.",
        "constant_baselines_audit": key_doc.get("constant_baselines_audit", {}),
        "regime_summary": m14.compute_track_regime_summary(bh_e1, bh_e2, e_regimes),
        "multiple_testing_entries": mt_e,
        "rows_ranked_by_entries_1x": rank_entries,
        "rows_ranked_by_exits_alpha": rank_exits,
        "week_bootstrap_entries_vs_wait": boot_e_vs_wait,
        "week_bootstrap_exits_vs_hold": boot_x_vs_hold,
    }
    REPORT_PATH.write_text(json.dumps(report, indent=2), encoding="utf-8")
    rel_p = ROOT / "docs" / "releases" / "tradebench_v1_gauntlet_report.json"
    rel_p.parent.mkdir(parents=True, exist_ok=True)
    rel_p.write_text(json.dumps(report, indent=2), encoding="utf-8")

    print("\n=== TALYON-TRADEBENCH v1.4 TRACK 3 — SEPARATE UNMIXED RANKINGS (ENTRIES 1x | EXITS ALPHA | AGENTIC) ===")
    print(f"  Multiple Testing 3A (vs WAIT): {mt_e['vs_wait_1x']['verdict']}")
    print(f"  Multiple Testing 3A (vs B&H) : {mt_e['vs_bh_1x']['verdict']}")
    print(f"{'Model / Baseline':<42} | {'Ent1x':>7} | {'Ent2x':>7} | {'AvgRR':>5} | {'TSc':>6} | {'E-PF':>5} | {'p2s(E)':>6} | {'ExAlp':>7} | {'Agent':>5}")
    print("-" * 116)
    for r in rank_entries:
        p2 = boot_e_vs_wait[r["model"]]["p_two_sided"]
        rr_s = f"{r['avg_rr']:5.2f}" if r.get("avg_rr") is not None else "    -"
        print(
            f"{r['model'][:42]:<42} | {r['entry_net_r_1x']:+7.2f} | {r['entry_net_r_2x']:+7.2f} | {rr_s} | {r['trade_score_1x']:+6.2f} | {r['entry_pf_1x']:5.2f} | "
            f"{p2:6.3f} | {r['exit_alpha_r']:+7.2f} | {r['agentic_score']:5.1f}"
        )


if __name__ == "__main__":
    main()
