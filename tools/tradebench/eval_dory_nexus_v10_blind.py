#!/usr/bin/env python3
"""100% Strictly Blind TradeBench v1.1.0 Evaluator for Wave 2 (`Dory-Nexus v10 Heavy` + `DoryExitCriticV10` + `TradeLM-4B`).

Reads ONLY the public blind packs (`live_recent_pack.json`, `tradebench_v1_pack.json`, `wf_pack_{2021..2026}.json`)
and evaluates strictly post-cutoff purged weights:
  - Track 2 (63 items): `data/models/dory_nexus_v10_heavy.{safetensors,_trees.json}` (`< 2025-01-01`, cal `2025`)
  - Track 3A (120 entries): `data/models/dory_nexus_v10_heavy_pre2024.{safetensors,_trees.json}` (`< 2023-01-01`, cal `2023`)
  - Track 3B (80 exits): `data/models/dory_exit_critic_v10_pre2024.safetensors` (`< 2023-01-01`, cal `2023`)
  - Track 3C (24 traps): `docs/releases/tradelm_4b_report.json` blind predictions (from `Qwen3-4B QLoRA + KL-RLVR`)
  - Track 4 & Track 6 (300 bars, 2021..2026): per-year strictly purged `build/tradebench_wf6yr/v10_heavy_folds/dory_fold_{yr}.*`

ZERO private-key reads during inference, ZERO hidden wrappers, ZERO temporal overlap!
Outputs standalone candidate report `docs/releases/wave2_dory_v10_blind_audit.json` WITHOUT mutating frozen v1.1.0 reports.
"""
from __future__ import annotations

import json
import pathlib
import struct
import sys
from typing import Any

import numpy as np
import torch
import torch.nn.functional as F

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import eval_talyon_v1 as etv1  # noqa: E402
import train_dory_nexus_v10_heavy_gpu as dory_mod  # noqa: E402


def load_safetensors_state(path: pathlib.Path) -> tuple[dict[str, torch.Tensor], dict[str, str]]:
    raw = path.read_bytes()
    hlen = struct.unpack("<Q", raw[:8])[0]
    hdr = json.loads(raw[8 : 8 + hlen].decode("utf-8"))
    meta = hdr.pop("__metadata__", {})
    body = raw[8 + hlen :]
    state: dict[str, torch.Tensor] = {}
    for k, info in hdr.items():
        s0, s1 = info["data_offsets"]
        arr = np.frombuffer(body[s0:s1], dtype=np.float32).reshape(info["shape"]).copy()
        state[k] = torch.from_numpy(arr)
    return state, meta


def eval_trees_json(trees_obj: dict[str, Any], x22: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """Pure-Python bit-exact evaluator for exported asymmetric GBDT (reg_long, reg_short, clf3)."""
    n = len(x22)

    def _run_reg(robj: dict[str, Any]) -> np.ndarray:
        out = np.full(n, float(robj["baseline"]), dtype=np.float64)
        for tr in robj["trees"]:
            fa, ta, la, ra, va, lfa = tr["f"], tr["t"], tr["l"], tr["r"], tr["v"], tr["leaf"]
            for i in range(n):
                idx = 0
                while not lfa[idx]:
                    idx = la[idx] if float(x22[i, fa[idx]]) <= ta[idx] else ra[idx]
                out[i] += va[idx]
        return out.astype(np.float32)

    ql = _run_reg(trees_obj["reg_long"])
    qs = _run_reg(trees_obj["reg_short"])
    cobj = trees_obj["clf3"]
    raw_c = np.tile(np.array(cobj["baseline"], dtype=np.float64), (n, 1))
    for c_idx in range(3):
        for tr in cobj["trees_by_cls"][c_idx]:
            fa, ta, la, ra, va, lfa = tr["f"], tr["t"], tr["l"], tr["r"], tr["v"], tr["leaf"]
            for i in range(n):
                idx = 0
                while not lfa[idx]:
                    idx = la[idx] if float(x22[i, fa[idx]]) <= ta[idx] else ra[idx]
                raw_c[i, c_idx] += va[idx]
    e = np.exp(raw_c - raw_c.max(axis=1, keepdims=True))
    probs = (e / np.maximum(e.sum(axis=1, keepdims=True), 1e-12)).astype(np.float32)
    return probs, np.column_stack([ql, qs]).astype(np.float32)


def _snap_to_x22_seq6(snap: dict[str, Any]) -> tuple[np.ndarray, np.ndarray]:
    x16 = etv1._snap_to_16f(snap)
    seq6 = dory_mod.tape6_list_to_seq4(snap.get("tape6", [100.0] * 6))[None, :, :]
    x22 = dory_mod.augment_asymmetric_22f(x16, seq6)
    return x22, seq6


@torch.no_grad()
def predict_entry_bundle(
    st_path: pathlib.Path,
    trees_path: pathlib.Path,
    items: list[dict[str, Any]],
) -> dict[str, dict[str, str]]:
    """Return strictly blind `{arm: {id: BUY|SELL|WAIT}}` for `dory_elastic` and `dory_hybrid`."""
    state, meta = load_safetensors_state(st_path)
    net = dory_mod.DoryNexusV10Heavy()
    net.load_state_dict(state)
    net.eval()

    trees_obj = json.loads(trees_path.read_text(encoding="utf-8"))
    x22_l, seq6_l, ids = [], [], []
    for it in items:
        x22, s6 = _snap_to_x22_seq6(it["snap"])
        x22_l.append(x22[0]); seq6_l.append(s6[0]); ids.append(str(it["id"]))
    X22 = np.asarray(x22_l, dtype=np.float32)
    S6 = np.asarray(seq6_l, dtype=np.float32)

    outs = net.forward_all_loops(torch.from_numpy(X22), torch.from_numpy(S6), budget=4)
    p2 = F.softmax(outs[1][0], dim=-1).numpy(); q2 = outs[1][1].numpy()
    p4 = F.softmax(outs[3][0], dim=-1).numpy(); q4 = outs[3][1].numpy()
    agree = (np.argmax(p2[:, :2], axis=1) == np.argmax(p4[:, :2], axis=1)) & (np.argmax(q2, axis=1) == np.argmax(q4, axis=1))

    gp, gq = eval_trees_json(trees_obj, X22)
    hp = 0.55 * p4 + 0.45 * gp
    hq = 0.55 * q4 + 0.45 * gq

    thr_e = float(meta.get("talyon.dory_el_thr", "0.42"))
    gap_e = float(meta.get("talyon.dory_el_gap", "0.08"))
    qm_e = float(meta.get("talyon.dory_el_qmin", "0.02"))
    thr_h = float(meta.get("talyon.hybrid_thr", "0.42"))
    gap_h = float(meta.get("talyon.hybrid_gap", "0.08"))
    qm_h = float(meta.get("talyon.hybrid_qmin", "0.02"))

    s_el = dory_mod.signals_from_scores(p4, q4, thr_e, gap_e, qm_e, agree_mask=agree)
    s_hy = dory_mod.signals_from_scores(hp, hq, thr_h, gap_h, qm_h, agree_mask=agree)
    lbl = {0: "BUY", 1: "SELL", 2: "WAIT"}
    return {
        "dory_elastic": {cid: lbl[int(a)] for cid, a in zip(ids, s_el)},
        "dory_hybrid": {cid: lbl[int(a)] for cid, a in zip(ids, s_hy)},
    }


@torch.no_grad()
def predict_exit_critic(critic_path: pathlib.Path, exit_items: list[dict[str, Any]]) -> dict[str, str]:
    state, meta = load_safetensors_state(critic_path)
    critic = dory_mod.DoryExitCriticV10()
    critic.load_state_dict(state)
    critic.eval()
    margin = float(meta.get("talyon.exit_margin", "0.0"))

    preds: dict[str, str] = {}
    for it in exit_items:
        x22, s6 = _snap_to_x22_seq6(it["snap"])
        side_s = 1.0 if str(it["pos"]["side"]).upper() == "LONG" else -1.0
        unr = float(it["pos"]["unr_r"])
        spr = max(float(x22[0, 14]), 0.0)
        pos_v = dory_mod.build_exit_pos_vec(
            np.array([side_s], dtype=np.float32),
            np.array([unr], dtype=np.float32),
            np.array([spr], dtype=np.float32),
        )
        q = critic(torch.from_numpy(x22), torch.from_numpy(s6), torch.from_numpy(pos_v), budget=4).numpy()[0]
        q_hold = float(q[0])
        q_part = float(q[1]) if unr >= 0.30 else -1e9
        q_exit = margin
        best = max((q_hold, "HOLD"), (q_part, "TAKE_PARTIAL_50_BE"), (q_exit, "EXIT_NOW"), key=lambda t: t[0])[1]
        preds[str(it["id"])] = best
    return preds


def main() -> None:
    report: dict[str, Any] = {"status": "ready"}

    # 1. Track 2 Blind 63-Item Pack
    t2_pack = json.loads((ROOT / "build" / "tradebench_v1" / "live_recent_pack.json").read_text(encoding="utf-8"))
    t2_key = json.loads((ROOT / "build" / "tradebench_v1" / "live_recent_private_key.json").read_text(encoding="utf-8"))
    t2_preds = predict_entry_bundle(
        ROOT / "data" / "models" / "dory_nexus_v10_heavy.safetensors",
        ROOT / "data" / "models" / "dory_nexus_v10_heavy_trees.json",
        t2_pack["items"],
    )
    import broker_specs as bs  # noqa: E402
    import score_live66_v1 as sl63  # noqa: E402
    report["track2_live63"] = {}
    for arm, pm in t2_preds.items():
        all_s = sl63._eval_preds(f"Dory-Nexus v10 ({arm})", "talyon_v10", t2_key["keys"], pm)
        uns_keys = [k for k in t2_key["keys"] if k["zero_shot_unseen"]]
        uns_s = sl63._eval_preds(f"Dory-Nexus v10 ({arm})", "talyon_v10", uns_keys, pm)
        report["track2_live63"][arm] = {"all_63": all_s, "unseen_39": uns_s}

    # 2. Track 3 Blind 224-Item Pack (Pre-2024 Entry + Pre-2024 Exit Critic + TradeLM-4B)
    t3_pack = json.loads((ROOT / "build" / "tradebench_v1" / "tradebench_v1_pack.json").read_text(encoding="utf-8"))
    t3_key = json.loads((ROOT / "build" / "tradebench_v1" / "tradebench_v1_private_key.json").read_text(encoding="utf-8"))
    e_items = [it for it in t3_pack["items"] if it["track"] == "E_blind_entry"]
    x_items = [it for it in t3_pack["items"] if it["track"] == "X_blind_exit"]
    t3_e_preds = predict_entry_bundle(
        ROOT / "data" / "models" / "dory_nexus_v10_heavy_pre2024.safetensors",
        ROOT / "data" / "models" / "dory_nexus_v10_heavy_pre2024_trees.json",
        e_items,
    )
    t3_x_preds = predict_exit_critic(ROOT / "data" / "models" / "dory_exit_critic_v10_pre2024.safetensors", x_items)
    t3c_rep_p = ROOT / "docs" / "releases" / "tradelm_4b_report.json"
    t3_t_preds = json.loads(t3c_rep_p.read_text(encoding="utf-8"))["tradelm_4b_blind_track3c"]["preds"] if t3c_rep_p.exists() else {}

    import score_v1 as sv1  # noqa: E402
    report["track3_gauntlet_224"] = {}
    for arm, e_map in t3_e_preds.items():
        full_p = {**e_map, **t3_x_preds, **t3_t_preds}
        row, *_ = sv1.score_predictions(
            f"Dory-Nexus v10 ({arm}) + ExitCritic + TradeLM-4B",
            "talyon_v10",
            full_p,
            t3_key["keys"],
            0.0,
            "1.24M + 4B QLoRA",
            "$0.00 local",
            True,
        )
        report["track3_gauntlet_224"][arm] = row

    # 3. Track 4 & Track 6 Strictly Purged Per-Year Walk-Forward (2021..2026)
    wf_dir = ROOT / "build" / "tradebench_wf6yr"
    wf_key = json.loads((wf_dir / "wf6yr_private_key.json").read_text(encoding="utf-8"))
    wf_preds_by_arm: dict[str, dict[str, str]] = {"dory_elastic": {}, "dory_hybrid": {}}
    for yr in range(2021, 2027):
        pack_yr = json.loads((wf_dir / f"wf_pack_{yr}.json").read_text(encoding="utf-8"))
        yr_res = predict_entry_bundle(
            wf_dir / "v10_heavy_folds" / f"dory_fold_{yr}.safetensors",
            wf_dir / "v10_heavy_folds" / f"dory_fold_{yr}_trees.json",
            pack_yr["items"],
        )
        for arm in ("dory_elastic", "dory_hybrid"):
            wf_preds_by_arm[arm].update(yr_res[arm])

    import score_wf6yr as swf  # noqa: E402
    import margin_and_broker_stress_v1 as mbs  # noqa: E402
    all_days = sorted({int(k["ts"]) // 86400 for k in wf_key["keys"]})
    tier_5k = next(t for t in bs.TIERS if float(t["start_usd"]) == 5000.0)
    report["track4_wf6yr_300"] = {}
    report["track6_broker_stress"] = {}
    for arm, pmap in wf_preds_by_arm.items():
        report["track4_wf6yr_300"][arm] = swf.eval_series(
            f"Dory-Nexus v10 ({arm})", wf_key["keys"], pmap, all_days, f"dory_v10_{arm}", family="talyon_v10", blind=True
        )
        stress_modes = {}
        for mode_cfg in mbs.ACCOUNT_MODES:
            stress_modes[mode_cfg["id"]] = mbs._simulate_event_driven_margin(
                wf_key["keys"], pmap, tier=tier_5k, mode=mode_cfg, use_margin_guard=True, actual_api_usd=0.0
            )
        report["track6_broker_stress"][arm] = stress_modes

    out_p = ROOT / "docs" / "releases" / "wave2_dory_v10_blind_audit.json"
    out_p.write_text(json.dumps(report, indent=2, default=lambda o: o.tolist() if hasattr(o, "tolist") else str(o)), encoding="utf-8")
    print(f"[BLIND AUDIT SAVED] -> {out_p}")
    for arm in ("dory_elastic", "dory_hybrid"):
        t2 = report["track2_live63"][arm]["all_63"]
        t2u = report["track2_live63"][arm]["unseen_39"]
        t3 = report["track3_gauntlet_224"][arm]
        t4 = report["track4_wf6yr_300"][arm]
        t6 = report["track6_broker_stress"][arm]
        m_str = " ".join(f"{k}={v.get('net_return_pct', v.get('ret_pct', 0.0)):+.1f}%(MC={v.get('margin_calls', 0)})" for k, v in t6.items())
        print(
            f"  [{arm:12s}] T2-63: {t2['net_r_1x']:+.2f}R/2x={t2['net_r_2x']:+.2f}R ({t2['trades']}t, uns={t2u['net_r_1x']:+.2f}R) | "
            f"T3A: {t3['entry_net_r_1x']:+.2f}R/2x={t3['entry_net_r_2x']:+.2f}R ({t3['entries_taken']}t) | "
            f"T3B: {t3['exit_alpha_r']:+.2f}R ({t3['exit_acc_pct']:.1f}%) | "
            f"T3C: {t3['agentic_score']:.1f} | "
            f"T4-WF: {t4['net_r_1x']:+.2f}R/2x={t4['net_r_2x']:+.2f}R ({t4['trades']}t, PF={t4['pf_1x']:.2f}, Sh={t4['sharpe_ann']:+.2f}, yrs={t4['pos_years']}/{t4['total_years']}) | "
            f"T6 $5K ON: {m_str}"
        )


if __name__ == "__main__":
    main()
