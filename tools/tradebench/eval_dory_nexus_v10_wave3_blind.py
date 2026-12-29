#!/usr/bin/env python3
"""100% Strictly Blind TradeBench v1.1.0 Audit for Wave 3 Specialists + Dynamic Timeframe Router + CVaR Exit Critic + CoT TradeLM-4B.

Evaluates strictly post-cutoff purged weights on frozen TradeBench v1.1.0 (ZERO overlap, ZERO wrappers):
  - Track 2 (63 Live Ticks): Pure H1 Intraday Specialist (`dory_intraday_v10.*`) + Dynamic Meta-Router (`argmax_tf E[Net R]`)
  - Track 3A (120 Blind Entries): Balanced Two-Sided Daily Specialist (`dory_daily_v10_pre2024.*`)
  - Track 3B (80 Blind Exits): Risk-Averse CVaR Exit Critic (`dory_exit_critic_cvar_v10_pre2024.safetensors`)
  - Track 3C (24 Traps): Structured-CoT `TradeLM-4B` (`docs/releases/tradelm_4b_cot_report.json`)
  - Track 4 & Track 6 (300 Bars, 2021..2026): Per-year strictly purged `v10_wave3_folds/dory_daily_fold_{yr}.*`
"""
from __future__ import annotations

import json
import pathlib
import sys
from typing import Any

import numpy as np
import torch
import torch.nn.functional as F

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import broker_specs as bs  # noqa: E402
import eval_dory_nexus_v10_blind as w2b  # noqa: E402
import margin_and_broker_stress_v1 as mbs  # noqa: E402
import score_live66_v1 as sl63  # noqa: E402
import score_v1 as sv1  # noqa: E402
import score_wf6yr as swf  # noqa: E402
import train_dory_nexus_v10_heavy_gpu as dory_mod  # noqa: E402


@torch.no_grad()
def infer_specialist_scores(
    st_path: pathlib.Path,
    trees_path: pathlib.Path,
    items: list[dict[str, Any]],
) -> dict[str, Any]:
    state, meta = w2b.load_safetensors_state(st_path)
    net = dory_mod.DoryNexusV10Heavy()
    net.load_state_dict(state)
    net.eval()
    trees_obj = json.loads(trees_path.read_text(encoding="utf-8"))

    x22_l, seq6_l, ids = [], [], []
    for it in items:
        x22, s6 = w2b._snap_to_x22_seq6(it["snap"])
        x22_l.append(x22[0]); seq6_l.append(s6[0]); ids.append(str(it["id"]))
    X22 = np.asarray(x22_l, dtype=np.float32)
    S6 = np.asarray(seq6_l, dtype=np.float32)

    outs = net.forward_all_loops(torch.from_numpy(X22), torch.from_numpy(S6), budget=4)
    p2 = F.softmax(outs[1][0], dim=-1).numpy(); q2 = outs[1][1].numpy()
    p4 = F.softmax(outs[3][0], dim=-1).numpy(); q4 = outs[3][1].numpy()
    agree = (np.argmax(p2[:, :2], axis=1) == np.argmax(p4[:, :2], axis=1)) & (np.argmax(q2, axis=1) == np.argmax(q4, axis=1))
    gp, gq = w2b.eval_trees_json(trees_obj, X22)

    wd = float(meta.get("talyon.w_dory", "0.50"))
    wg = float(meta.get("talyon.w_gbdt", "0.50"))
    hp = wd * p4 + wg * gp
    hq = wd * q4 + wg * gq

    thr_e = float(meta.get("talyon.dory_el_thr", "0.38"))
    gap_e = float(meta.get("talyon.dory_el_gap", "0.06"))
    qm_e = float(meta.get("talyon.dory_el_qmin", "0.00"))
    thr_h = float(meta.get("talyon.hybrid_thr", "0.38"))
    gap_h = float(meta.get("talyon.hybrid_gap", "0.06"))
    qm_h = float(meta.get("talyon.hybrid_qmin", "0.00"))
    thr_g = float(meta.get("talyon.gbdt_thr", thr_h))
    gap_g = float(meta.get("talyon.gbdt_gap", gap_h))
    qm_g = float(meta.get("talyon.gbdt_qmin", qm_h))

    lbl = {0: "BUY", 1: "SELL", 2: "WAIT"}
    s_el = dory_mod.signals_from_scores(p4, q4, thr_e, gap_e, qm_e, agree_mask=agree)
    s_gb = dory_mod.signals_from_scores(gp, gq, thr_g, gap_g, qm_g)
    s_hy = dory_mod.signals_from_scores(hp, hq, thr_h, gap_h, qm_h, agree_mask=agree)

    return {
        "ids": ids,
        "hp": hp, "hq": hq, "agree": agree,
        "dory_el": {cid: lbl[int(a)] for cid, a in zip(ids, s_el)},
        "gbdt": {cid: lbl[int(a)] for cid, a in zip(ids, s_gb)},
        "hybrid": {cid: lbl[int(a)] for cid, a in zip(ids, s_hy)},
    }


def route_dynamic_timeframe(intra: dict[str, Any], daily: dict[str, Any]) -> dict[str, str]:
    """Dynamic Multi-Timeframe Meta-Router: picks whichever timeframe (Intraday vs Daily) has the higher
    positive calibrated expected post-spread edge `E[Net R]` on that bar/day (abstains WAIT if neither qualifies)."""
    out: dict[str, str] = {}
    for i, cid in enumerate(intra["ids"]):
        a_in = intra["hybrid"][cid]
        a_da = daily["hybrid"][cid]
        e_in = float(intra["hq"][i, 0] if a_in == "BUY" else (intra["hq"][i, 1] if a_in == "SELL" else -9.0))
        e_da = float(daily["hq"][i, 0] if a_da == "BUY" else (daily["hq"][i, 1] if a_da == "SELL" else -9.0))
        if a_in == "WAIT" and a_da == "WAIT":
            out[cid] = "WAIT"
        elif a_in != "WAIT" and a_da == "WAIT":
            out[cid] = a_in
        elif a_da != "WAIT" and a_in == "WAIT":
            out[cid] = a_da
        elif a_in == a_da:
            out[cid] = a_in
        else:
            # Conflict between timeframes: only trade if one has strictly dominant expected edge (+0.05R margin)
            if e_in > e_da + 0.05:
                out[cid] = a_in
            elif e_da > e_in + 0.05:
                out[cid] = a_da
            else:
                out[cid] = "WAIT"
    return out


@torch.no_grad()
def predict_cvar_exit(critic_path: pathlib.Path, exit_items: list[dict[str, Any]]) -> dict[str, str]:
    state, meta = w2b.load_safetensors_state(critic_path)
    critic = dory_mod.DoryExitCriticV10()
    critic.load_state_dict(state)
    critic.eval()
    m_neg = float(meta.get("talyon.m_neg", "0.04"))
    m_pos = float(meta.get("talyon.m_pos", "0.02"))
    m_part = float(meta.get("talyon.m_part", "0.02"))

    preds: dict[str, str] = {}
    for it in exit_items:
        x22, s6 = w2b._snap_to_x22_seq6(it["snap"])
        side_s = 1.0 if str(it["pos"]["side"]).upper() == "LONG" else -1.0
        unr = float(it["pos"]["unr_r"])
        spr = max(float(x22[0, 14]), 0.0)
        pos_v = dory_mod.build_exit_pos_vec(
            np.array([side_s], dtype=np.float32),
            np.array([unr], dtype=np.float32),
            np.array([spr], dtype=np.float32),
        )
        q = critic(torch.from_numpy(x22), torch.from_numpy(s6), torch.from_numpy(pos_v), budget=4).numpy()[0]
        qh = float(q[0]) - (m_neg if unr < 0.0 else m_pos)
        qp = float(q[1]) - m_part if unr >= 0.30 else -1e9
        best = max((qh, "HOLD"), (qp, "TAKE_PARTIAL_50_BE"), (0.0, "EXIT_NOW"), key=lambda t: t[0])[1]
        preds[str(it["id"])] = best
    return preds


def main() -> None:
    report: dict[str, Any] = {}

    # 1. Track 2 (63 Live Ticks): Pure Intraday Specialist + Dynamic Meta-Router
    t2_pack = json.loads((ROOT / "build" / "tradebench_v1" / "live_recent_pack.json").read_text(encoding="utf-8"))
    t2_key = json.loads((ROOT / "build" / "tradebench_v1" / "live_recent_private_key.json").read_text(encoding="utf-8"))
    in_t2 = infer_specialist_scores(
        ROOT / "data" / "models" / "dory_intraday_v10.safetensors",
        ROOT / "data" / "models" / "dory_intraday_v10_trees.json",
        t2_pack["items"],
    )
    da_t2 = infer_specialist_scores(
        ROOT / "data" / "models" / "dory_daily_v10.safetensors",
        ROOT / "data" / "models" / "dory_daily_v10_trees.json",
        t2_pack["items"],
    )
    routed_t2 = route_dynamic_timeframe(in_t2, da_t2)
    report["track2_live63"] = {}
    for label, pm in (
        ("intraday_dory_el", in_t2["dory_el"]),
        ("intraday_gbdt", in_t2["gbdt"]),
        ("intraday_hybrid", in_t2["hybrid"]),
        ("dynamic_router", routed_t2),
    ):
        report["track2_live63"][label] = sl63._eval_preds(f"Wave3 ({label})", "talyon_v10", t2_key["keys"], pm)

    # 2. Track 3 (224 Blind Gauntlet): Balanced Pre-2024 Daily + CVaR Pre-2024 Exit + CoT TradeLM-4B
    t3_pack = json.loads((ROOT / "build" / "tradebench_v1" / "tradebench_v1_pack.json").read_text(encoding="utf-8"))
    t3_key = json.loads((ROOT / "build" / "tradebench_v1" / "tradebench_v1_private_key.json").read_text(encoding="utf-8"))
    e_items = [it for it in t3_pack["items"] if it["track"] == "E_blind_entry"]
    x_items = [it for it in t3_pack["items"] if it["track"] == "X_blind_exit"]

    da_t3 = infer_specialist_scores(
        ROOT / "data" / "models" / "dory_daily_v10_pre2024.safetensors",
        ROOT / "data" / "models" / "dory_daily_v10_pre2024_trees.json",
        e_items,
    )
    x_cvar = predict_cvar_exit(ROOT / "data" / "models" / "dory_exit_critic_cvar_v10_pre2024.safetensors", x_items)
    cot_p = ROOT / "docs" / "releases" / "tradelm_4b_cot_report.json"
    t3c_preds = json.loads(cot_p.read_text(encoding="utf-8"))["tradelm_4b_cot_blind_track3c"]["preds"] if cot_p.exists() else {}

    report["track3_gauntlet_224"] = {}
    for arm in ("dory_el", "gbdt", "hybrid"):
        full_p = {**da_t3[arm], **x_cvar, **t3c_preds}
        row, *_ = sv1.score_predictions(
            f"Wave3 Daily ({arm}) + CVaR Exit + TradeLM-4B CoT",
            "talyon_v10", full_p, t3_key["keys"], 0.0, "1.24M + 4B CoT", "$0.00 local", True,
        )
        report["track3_gauntlet_224"][arm] = row

    # 3. Track 4 & Track 6 (300 Blind 6-Yr Purged WF)
    wf_dir = ROOT / "build" / "tradebench_wf6yr"
    wf_key = json.loads((wf_dir / "wf6yr_private_key.json").read_text(encoding="utf-8"))
    wf_maps: dict[str, dict[str, str]] = {"dory_el": {}, "gbdt": {}, "hybrid": {}}
    for yr in range(2021, 2027):
        py = json.loads((wf_dir / f"wf_pack_{yr}.json").read_text(encoding="utf-8"))
        yr_r = infer_specialist_scores(
            wf_dir / "v10_wave3_folds" / f"dory_daily_fold_{yr}.safetensors",
            wf_dir / "v10_wave3_folds" / f"dory_daily_fold_{yr}_trees.json",
            py["items"],
        )
        for arm in ("dory_el", "gbdt", "hybrid"):
            wf_maps[arm].update(yr_r[arm])

    all_days = sorted({int(k["ts"]) // 86400 for k in wf_key["keys"]})
    tier_5k = next(t for t in bs.TIERS if float(t["start_usd"]) == 5000.0)
    report["track4_wf6yr_300"] = {}
    report["track6_broker_stress"] = {}
    for arm, pmap in wf_maps.items():
        r4 = swf.eval_series(f"Wave3 Daily ({arm})", wf_key["keys"], pmap, all_days, f"wave3_{arm}", family="talyon_v10", blind=True)
        report["track4_wf6yr_300"][arm] = {k: v for k, v in r4.items() if not k.startswith("_")}
        report["track6_broker_stress"][arm] = {
            m["id"]: mbs._simulate_event_driven_margin(wf_key["keys"], pmap, tier=tier_5k, mode=m, use_margin_guard=True, actual_api_usd=0.0)
            for m in mbs.ACCOUNT_MODES
        }

    out_p = ROOT / "docs" / "releases" / "wave3_dory_v10_blind_audit.json"
    out_p.write_text(json.dumps(report, indent=2, default=lambda o: o.tolist() if hasattr(o, "tolist") else str(o)), encoding="utf-8")
    print(f"[WAVE 3 BLIND AUDIT SAVED] -> {out_p}")
    for k, v in report["track2_live63"].items():
        a = v["all_63_items"]; u = v["unseen_39_items"]
        print(f"  [T2-63 {k:17s}] 1x={a['net_r_1x']:+6.2f}R 2x={a['net_r_2x']:+6.2f}R ({a['trades']}t, B={a['buy_n']}/S={a['sell_n']}) | uns39={u['net_r_1x']:+6.2f}R")
    for arm in ("dory_el", "gbdt", "hybrid"):
        r3 = report["track3_gauntlet_224"][arm]
        r4 = report["track4_wf6yr_300"][arm]
        r6 = report["track6_broker_stress"][arm]
        m6 = " ".join(f"{k[:4]}={v['gross_roi_pct']:+.1f}%" for k, v in r6.items())
        print(
            f"  [T3/4/6 {arm:7s}] T3A={r3['entry_net_r_1x']:+6.2f}R/2x={r3['entry_net_r_2x']:+6.2f}R ({r3['entries_taken']}t B={r3['buy_trades']}/S={r3['sell_trades']}) | "
            f"T3B={r3['exit_alpha_r']:+6.2f}R ({r3['exit_acc_pct']:.1f}%) | T3C={r3['agentic_score']:.1f} | "
            f"T4={r4['net_r_1x']:+6.2f}R/2x={r4['net_r_2x']:+6.2f}R ({r4['trades']}t B={r4['buy_trades']}/S={r4['sell_trades']} PF={r4['pf']:.2f} yrs={r4['pos_years']}/6) | T6 $5K: {m6}"
        )


if __name__ == "__main__":
    main()
