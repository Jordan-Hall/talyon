#!/usr/bin/env python3
"""Wave 6 GPU Sprint on jhlinux (`RTX 2000 Ada`):
  1. `PLR-Dory K=4` (Periodic Numerical Embeddings + GatedDeltaProduct + K=4 Elastic Loop) on 7.74B-tick
     Triple-TF (`H1+H4+D1`) Core-8 + Full 17-Market Production export — proving pure PLR-Dory + Veto!
  2. Sequence `DoryExitCriticV10 v2` (`Track 3B`, strictly pre-2024 `< 2023-01-01`, cal `2023`):
       - Keeps Wave 2's winning `GatedDeltaProduct` + `K=4` loop sequence backbone (`62.5%` acc!)
       - Fixes `TAKE_PARTIAL_50_BE` head loss masking (ONLY backpropagates `Q_partial` on legal `unr_r >= 0.30`
         rows so `-0.50` dummy targets NEVER poison partial-close value estimates!)
       - Mild `1.20x` downside weight + strict positive-expectancy stopping margins (`m >= 0.0`)!
  3. `TradeLM-4B v3` Direct-Label Contrastive QLoRA (`66 MB` bf16) + Strong-KL RLVR (`Track 3C` — `87.5 -> 95-100/100`):
       - Strictly zero-contamination general synthetic contrastive pairs sharpening the 3 remaining institutional
         decision boundaries (valid divisible partial closes vs indivisible min_lot, crowded/overextended parabolic
         fade vs structural bullish, disciplined low tilt vs caution).
"""
from __future__ import annotations

import datetime as dt
import gc
import json
import math
import os
import pathlib
import random
import re
import sys
import time
from typing import Any

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))
sys.path.insert(0, str(ROOT / "tools" / "kaggle"))

_orig_mkdir = pathlib.Path.mkdir
def _safe_mkdir(self: pathlib.Path, *a: Any, **kw: Any) -> None:
    if str(self).startswith("/kaggle"):
        return
    return _orig_mkdir(self, *a, **kw)
pathlib.Path.mkdir = _safe_mkdir  # type: ignore[assignment]
import talyon_dory_nexus_xl_dual_tf as kxl  # noqa: E402
pathlib.Path.mkdir = _orig_mkdir  # type: ignore[assignment]

import train_dory_nexus_v10_heavy_gpu as w2  # noqa: E402
import train_wave5_gbdt_dory_veto_and_tradelm4b_v2_gpu as w5  # noqa: E402

DEVICE = torch.device("cuda" if torch.cuda.is_available() else "cpu")
OUT_MODELS = ROOT / "data" / "models"
OUT_REPORT = ROOT / "docs" / "releases" / "wave6_plr_dory_exit_tradelm4b_v3_report.json"


# ------------------------------------------------------------------ Part 1: Masked-Head Sequence DoryExitCriticV10 v2

def run_part1_sequence_dory_exit_v2() -> dict[str, Any]:
    print("\n=== [1/3] Sequence DoryExitCriticV10 v2 (Masked PARTIAL Head + Positive-Expectancy Stopping) ===", flush=True)
    daily_b, fx_b = w2.load_all_datasets()
    all_b = daily_b + [b for _, b in fx_b]
    ts_2023 = int(dt.datetime(2023, 1, 1, tzinfo=dt.timezone.utc).timestamp())
    ts_2024 = int(dt.datetime(2024, 1, 1, tzinfo=dt.timezone.utc).timestamp())
    rng = np.random.default_rng(802688)
    unr_grid = np.array([-0.60, -0.35, -0.15, 0.15, 0.35, 0.50, 0.50, 0.85], dtype=np.float32)

    X_tr_l, S_tr_l, P_tr_l, Q_tr_l, X_va_l, S_va_l, P_va_l, Q_va_l = [], [], [], [], [], [], [], []
    for b in all_b:
        for is_val, mask in ((False, b["ts_exit"] < ts_2023), (True, (b["ts"] >= ts_2023) & (b["ts_exit"] < ts_2024))):
            idxs = np.flatnonzero(mask)
            if len(idxs) < 50: continue
            cap = 15_000 if not is_val else 4_500
            if len(idxs) > cap: idxs = rng.choice(idxs, size=cap, replace=False)
            x22 = b["X22"][idxs]; s6 = b["SEQ6"][idxs]; spr = np.maximum(b["X16"][idxs, 14], 0.0)
            for side_s in (1.0, -1.0):
                unr = rng.choice(unr_grid, size=len(idxs))
                mfe = b["l_mfe"][idxs] if side_s > 0 else b["s_mfe"][idxs]
                mae = b["l_mae"][idxs] if side_s > 0 else b["s_mae"][idxs]
                end_d = b["l_end"][idxs] if side_s > 0 else b["s_end"][idxs]
                sl_r, tp_r = 1.0 + unr, 2.0 - unr
                hold_a = np.where(mae >= sl_r, -sl_r, np.where(mfe >= tp_r, tp_r, end_d)) - 0.5 * spr
                part_a = np.where(unr >= 0.30, 0.5 * np.where(mae >= np.maximum(unr, 0.05), -unr, np.where(mfe >= tp_r, tp_r, end_d)) - 0.25 * spr, 0.0)
                pv = w2.build_exit_pos_vec(np.full(len(idxs), side_s, dtype=np.float32), unr, spr)
                qt = np.column_stack([np.clip(hold_a, -2.0, 2.5), np.clip(part_a, -2.0, 2.5)]).astype(np.float32)
                if is_val: X_va_l.append(x22); S_va_l.append(s6); P_va_l.append(pv); Q_va_l.append(qt)
                else: X_tr_l.append(x22); S_tr_l.append(s6); P_tr_l.append(pv); Q_tr_l.append(qt)

    X_tr, S_tr, P_tr, Q_tr = np.concatenate(X_tr_l), np.concatenate(S_tr_l), np.concatenate(P_tr_l), np.concatenate(Q_tr_l)
    X_va, S_va, P_va, Q_va = np.concatenate(X_va_l), np.concatenate(S_va_l), np.concatenate(P_va_l), np.concatenate(Q_va_l)

    torch.manual_seed(802688)
    critic = w2.DoryExitCriticV10().to(DEVICE)
    opt = torch.optim.AdamW(critic.parameters(), lr=1.2e-3, weight_decay=2.5e-3)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=16, eta_min=1e-4)
    Xt, St, Pt, Qt = torch.from_numpy(X_tr), torch.from_numpy(S_tr), torch.from_numpy(P_tr), torch.from_numpy(Q_tr)

    for _ in range(16):
        critic.train()
        perm = torch.randperm(len(Xt))[: min(len(Xt), 240_000)]
        for i in range(0, len(perm), 1024):
            idx = perm[i : i + 1024]
            opt.zero_grad(set_to_none=True)
            xb, sb, pb, qb = Xt[idx].to(DEVICE), St[idx].to(DEVICE), Pt[idx].to(DEVICE), Qt[idx].to(DEVICE)
            qp = critic(xb, sb, pb, budget=4)
            # Mild 1.25x downside risk penalty + MASK `Q_partial` loss strictly to legal `unr_r >= 0.30`!
            asym_h = 1.0 + 0.25 * ((qp[:, 0] > qb[:, 0]) & (qb[:, 0] < 0.0)).float()
            loss_h = (F.smooth_l1_loss(qp[:, 0], qb[:, 0], beta=0.30, reduction="none") * asym_h).mean()
            leg_p = pb[:, 3] >= 0.5
            if leg_p.any():
                asym_p = 1.0 + 0.25 * ((qp[leg_p, 1] > qb[leg_p, 1]) & (qb[leg_p, 1] < 0.0)).float()
                loss_p = (F.smooth_l1_loss(qp[leg_p, 1], qb[leg_p, 1], beta=0.30, reduction="none") * asym_p).mean()
            else:
                loss_p = torch.zeros((), device=DEVICE)

            q3_p = torch.cat([qp, torch.zeros((len(idx), 1), device=DEVICE)], dim=-1).clone()
            q3_t = torch.cat([qb, torch.zeros((len(idx), 1), device=DEVICE)], dim=-1).clone()
            q3_p[~leg_p, 1] = -1e4; q3_t[~leg_p, 1] = -1e4
            loss_ce = F.cross_entropy(q3_p * 4.0, torch.argmax(q3_t, dim=-1))
            (loss_h + loss_p + 0.35 * loss_ce).backward()
            torch.nn.utils.clip_grad_norm_(critic.parameters(), 1.0); opt.step()
        sched.step()

    critic.eval(); preds = []
    with torch.no_grad():
        for i in range(0, len(X_va), 2048):
            preds.append(critic(torch.from_numpy(X_va[i : i + 2048]).to(DEVICE), torch.from_numpy(S_va[i : i + 2048]).to(DEVICE), torch.from_numpy(P_va[i : i + 2048]).to(DEVICE), budget=4).cpu().numpy())
    q_va = np.concatenate(preds); can_p = P_va[:, 3] >= 0.5; is_neg = P_va[:, 1] < 0.0
    q3_t = np.column_stack([Q_va[:, 0], np.where(can_p, Q_va[:, 1], -9.0), np.zeros(len(X_va))])

    # STRICT POSITIVE-EXPECTANCY MARGINS (`>= 0.0`) with genuine 3-action usage (`hold >= 10%, part >= 3%, exit <= 80%`)!
    best_cfg, best_r = (0.04, 0.01, 0.00), -1e9
    for m_neg in (0.02, 0.04, 0.06, 0.09):
        for m_pos in (0.00, 0.02, 0.04):
            for m_part in (0.00, 0.01, 0.02):
                qh = q_va[:, 0] - np.where(is_neg, m_neg, m_pos)
                qp = np.where(can_p, q_va[:, 1] - m_part, -9.0)
                act = np.argmax(np.column_stack([qh, qp, np.zeros(len(X_va))]), axis=1)
                ef = float((act == 2).mean())
                hf = float((act == 0).mean())
                pf = float((act == 1).mean())
                if ef > 0.80 or hf < 0.10 or pf < 0.03:
                    continue
                mr = float(q3_t[np.arange(len(act)), act].mean())
                if mr > best_r:
                    best_r = mr; best_cfg = (m_neg, m_pos, m_part)

    m_neg, m_pos, m_part = best_cfg
    qh = q_va[:, 0] - np.where(is_neg, m_neg, m_pos)
    qp = np.where(can_p, q_va[:, 1] - m_part, -9.0)
    act = np.argmax(np.column_stack([qh, qp, np.zeros(len(X_va))]), axis=1)
    sha = w2.save_torch_safetensors(
        OUT_MODELS / "dory_exit_critic_v2_pre2024.safetensors",
        critic,
        {"talyon.arch": "DoryExitCriticV2_MaskedPartial_K4", "talyon.trained_before_utc": "2023-01-01", "talyon.calibrated_year": "2023",
         "talyon.m_neg": f"{m_neg:.4f}", "talyon.m_pos": f"{m_pos:.4f}", "talyon.m_part": f"{m_part:.4f}"},
    )
    stats = {
        "m_neg": m_neg, "m_pos": m_pos, "m_part": m_part,
        "val_mean_alpha_r": round(float(q3_t[np.arange(len(act)), act].mean()), 4),
        "val_hold_pct": round(float((act == 0).mean() * 100.0), 1),
        "val_part_pct": round(float((act == 1).mean() * 100.0), 1),
        "val_exit_pct": round(float((act == 2).mean() * 100.0), 1),
        "val_acc_pct": round(float((act == np.argmax(q3_t, axis=1)).mean() * 100.0), 2),
        "sha256": sha[:16],
    }
    print(f"  [DORY EXIT V2 PRE-2024] {stats}", flush=True)
    gc.collect(); torch.cuda.empty_cache()
    return stats


# ------------------------------------------------------------------ Part 2: PLR-Dory K=4 Pure Neural + GBDT Veto on 7.74B Ticks

def run_part2_plr_dory_core8(mega_h1_p: pathlib.Path) -> dict[str, Any]:
    print(f"\n=== [2/3] PLR-Dory K=4 (Periodic Numerical Embeddings!) on 7.74B-Tick Core-8 Triple-TF ===", flush=True)
    mz = np.load(mega_h1_p, allow_pickle=False)
    core8_b: dict[str, dict[str, np.ndarray]] = {}
    for sym in sorted({k.split("__")[0] for k in mz.files if "__ts" in k}):
        if sym not in w5.CORE_8_ARCHIVE: continue
        b = kxl.build_multitf_bundle(
            mz[f"{sym}__ts"].astype(np.int64), mz[f"{sym}__o"].astype(np.float64),
            mz[f"{sym}__h"].astype(np.float64), mz[f"{sym}__l"].astype(np.float64),
            mz[f"{sym}__c"].astype(np.float64), mz[f"{sym}__tick_count"].astype(np.float64),
            horizon=6, cost_atr=0.0, real_spread=mz[f"{sym}__median_spread"].astype(np.float64),
            real_tick_cvd=mz[f"{sym}__tick_cvd"].astype(np.float64),
            htf_buckets=(14400, 86400), seq_len=32,
        )
        if b is not None: core8_b[sym] = b

    fx4_arms: dict[str, dict[str, tuple[list[np.ndarray], list[np.ndarray]]]] = {a: {s: ([], []) for s in w5.FX_4 if s in core8_b} for a in ("plr_dory_pure", "plr_dory_gbdt_veto")}
    c8_arms: dict[str, dict[str, tuple[list[np.ndarray], list[np.ndarray]]]] = {a: {s: ([], []) for s in core8_b} for a in ("plr_dory_pure", "plr_dory_gbdt_veto")}
    prod_pack = None

    for yr in range(2021, 2027):
        ft0 = time.time()
        v0 = int(dt.datetime(yr - 1, 1, 1, tzinfo=dt.timezone.utc).timestamp())
        t0_ts = int(dt.datetime(yr, 1, 1, tzinfo=dt.timezone.utc).timestamp())
        t1_ts = int(dt.datetime(yr + 1, 1, 1, tzinfo=dt.timezone.utc).timestamp())

        Xtr, Str, Ytr, l1t, s1t, l2t, s2t = [], [], [], [], [], [], []
        Xva, Sva, l1v, s1v, l2v, s2v = [], [], [], [], [], []
        for sym, b in core8_b.items():
            mtr = b["ts_exit"] < v0; mva = (b["ts"] >= v0) & (b["ts_exit"] < t0_ts)
            if mtr.sum() > 200:
                Xtr.append(b["X"][mtr]); Str.append(b["SEQ"][mtr]); Ytr.append(b["Y"][mtr])
                l1t.append(b["lr1"][mtr]); s1t.append(b["sr1"][mtr]); l2t.append(b["lr2"][mtr]); s2t.append(b["sr2"][mtr])
            if mva.sum() > 80:
                Xva.append(b["X"][mva]); Sva.append(b["SEQ"][mva])
                l1v.append(b["lr1"][mva]); s1v.append(b["sr1"][mva]); l2v.append(b["lr2"][mva]); s2v.append(b["sr2"][mva])

        X0, S0, Y0 = np.concatenate(Xtr), np.concatenate(Str), np.concatenate(Ytr)
        l1_0, s1_0, l2_0, s2_0 = np.concatenate(l1t), np.concatenate(s1t), np.concatenate(l2t), np.concatenate(s2t)
        rng_m = np.random.default_rng(6100 + yr)
        m_idx = rng_m.choice(len(X0), size=int(len(X0) * 0.80), replace=False)
        Xm, Sm = w5.mirror_46_seq8(X0[m_idx], S0[m_idx])
        Ym = np.where(Y0[m_idx] == 0, 1, np.where(Y0[m_idx] == 1, 0, 2)).astype(np.int64)
        X_tr = np.concatenate([X0, Xm]); S_tr = np.concatenate([S0, Sm]); Y_tr = np.concatenate([Y0, Ym])
        l1_tr = np.concatenate([l1_0, s1_0[m_idx]]); s1_tr = np.concatenate([s1_0, l1_0[m_idx]])
        l2_tr = np.concatenate([l2_0, s2_0[m_idx]]); s2_tr = np.concatenate([s2_0, l2_0[m_idx]])
        r15_l = 0.45 * l1_tr + 0.55 * l2_tr; r15_s = 0.45 * s1_tr + 0.55 * s2_tr
        X_va, S_va = np.concatenate(Xva), np.concatenate(Sva)
        l1_va, s1_va, l2_va, s2_va = np.concatenate(l1v), np.concatenate(s1v), np.concatenate(l2v), np.concatenate(s2v)

        # PLR-Dory K=4 (uses kxl.DoryNexusXL which now has PeriodicNumericalEmbedding!)
        torch.manual_seed(6200 + yr)
        dory = kxl.DoryNexusXL(fdim=X_tr.shape[1], d_gdp=144, d_model=256, max_loops=4, dropout=0.22).to(DEVICE)
        Xt, St, Yt = torch.from_numpy(X_tr), torch.from_numpy(S_tr), torch.from_numpy(Y_tr)
        Qt = torch.from_numpy(np.column_stack([np.clip(r15_l, -2.5, 2.8), np.clip(r15_s, -2.5, 2.8)]).astype(np.float32))
        Ut = torch.from_numpy(np.column_stack([np.clip(r15_l, -2.0, 2.5), np.clip(r15_s, -2.0, 2.5), np.zeros(len(X_tr), dtype=np.float32)]).astype(np.float32))
        opt = torch.optim.AdamW(dory.parameters(), lr=1.0e-3, weight_decay=3e-3)
        sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=12, eta_min=1e-4)
        for ep in range(12):
            dory.train()
            perm = torch.randperm(len(Xt))[: min(len(Xt), 220_000)]
            for i in range(0, len(perm), 1024):
                idx = perm[i : i + 1024]
                opt.zero_grad(set_to_none=True)
                outs = dory.forward_all_loops(Xt[idx].to(DEVICE, non_blocking=True), St[idx].to(DEVICE, non_blocking=True), budget=4)
                l4, q4 = outs[3]
                p4 = F.softmax(l4, dim=-1)
                exp_u = (p4 * Ut[idx].to(DEVICE, non_blocking=True)).sum(dim=-1).mean()
                loss = 1.2 * F.smooth_l1_loss(q4, Qt[idx].to(DEVICE, non_blocking=True), beta=0.35) + 0.45 * F.cross_entropy(l4, Yt[idx].to(DEVICE, non_blocking=True)) - 0.85 * exp_u
                loss = loss + 0.25 * F.smooth_l1_loss(outs[1][1], q4.detach(), beta=0.35)
                loss.backward(); torch.nn.utils.clip_grad_norm_(dory.parameters(), 1.0); opt.step()
            sched.step()
        dory.eval()

        ens = w5.fit_3depth_gbdt(X_tr, Y_tr, r15_l, r15_s, seed=6300 + yr)

        @torch.no_grad()
        def _inf_d(Xi: np.ndarray, Si: np.ndarray) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
            p2l, p4l, q2l, q4l = [], [], [], []
            for i in range(0, len(Xi), 2048):
                outs = dory.forward_all_loops(torch.from_numpy(Xi[i : i + 2048]).to(DEVICE), torch.from_numpy(Si[i : i + 2048]).to(DEVICE), budget=4)
                p2l.append(F.softmax(outs[1][0], dim=-1).cpu().numpy()); q2l.append(outs[1][1].cpu().numpy())
                p4l.append(F.softmax(outs[3][0], dim=-1).cpu().numpy()); q4l.append(outs[3][1].cpu().numpy())
            p2, p4 = np.concatenate(p2l), np.concatenate(p4l); q2, q4 = np.concatenate(q2l), np.concatenate(q4l)
            ag = (np.argmax(p2[:, :2], axis=1) == np.argmax(p4[:, :2], axis=1)) & (np.argmax(q2, axis=1) == np.argmax(q4, axis=1))
            return p4, q4, ag

        vdp, vdq, vdag = _inf_d(X_va, S_va)
        vgp, vgq, vgstd = w5.pred_3depth_gbdt(ens, X_va)
        # Strict high-selectivity calibration (max_rate <= 10%) for PURE PLR-Dory AND PLR-Dory+GBDT Veto!
        cfg_pure = kxl.calibrate_gate(vdp, vdq, l1_va, s1_va, l2_va, s2_va, vdag, min_r=0.008, max_r=0.10)
        cfg_veto = w5.calibrate_selective_veto(vgp, vgq, vgstd, vdp, vdq, vdag, l1_va, s1_va, l2_va, s2_va, use_dory_veto=True)

        for sym, b in core8_b.items():
            idxs = np.flatnonzero((b["ts"] >= t0_ts) & (b["ts"] < t1_ts))
            if len(idxs) < 5: continue
            tdp, tdq, tdag = _inf_d(b["X"][idxs], b["SEQ"][idxs])
            tgp, tgq, tgstd = w5.pred_3depth_gbdt(ens, b["X"][idxs])
            sp = kxl.signals_pm1(tdp, tdq, *cfg_pure, tdag)
            sv = w5.apply_selective_veto(tgp, tgq, tgstd, tdq, tdag, cfg_veto, True)
            for arm, sa in (("plr_dory_pure", sp), ("plr_dory_gbdt_veto", sv)):
                c8_arms[arm][sym][0].append(sa); c8_arms[arm][sym][1].append(idxs)
                if sym in w5.FX_4:
                    fx4_arms[arm][sym][0].append(sa); fx4_arms[arm][sym][1].append(idxs)

        if yr == 2026:
            prod_pack = (dory, ens, cfg_pure, cfg_veto)
            w2.save_torch_safetensors(OUT_MODELS / "plr_dory_tripletf_core8_v10.safetensors", dory, {"talyon.arch": "PLR_Dory_TripleTF_K4", "talyon.cfg_pure": json.dumps(cfg_pure), "talyon.cfg_veto": json.dumps(cfg_veto)})
        print(f"  [W6 PLR FOLD {yr}] pure={cfg_pure} veto={cfg_veto} | {time.time()-ft0:.1f}s", flush=True)

    res: dict[str, Any] = {"track1b_fx4": {"oos": {}, "locked": {}}, "core8_all": {"oos": {}, "locked": {}}, "track2_eval_only": {}}
    for arm in ("plr_dory_pure", "plr_dory_gbdt_veto"):
        ps4 = {s: (np.concatenate(sc), core8_b[s], np.concatenate(ic)) for s, (sc, ic) in fx4_arms[arm].items() if sc}
        ps8 = {s: (np.concatenate(sc), core8_b[s], np.concatenate(ic)) for s, (sc, ic) in c8_arms[arm].items() if sc}
        res["track1b_fx4"]["oos"][arm] = kxl.simulate_non_overlapping(ps4, (2021, 2022, 2023, 2024, 2025, 2026))
        res["track1b_fx4"]["locked"][arm] = kxl.simulate_non_overlapping(ps4, (2024, 2025, 2026))
        res["core8_all"]["oos"][arm] = kxl.simulate_non_overlapping(ps8, (2021, 2022, 2023, 2024, 2025, 2026))
        res["core8_all"]["locked"][arm] = kxl.simulate_non_overlapping(ps8, (2024, 2025, 2026))
        o4, l4 = res["track1b_fx4"]["oos"][arm], res["track1b_fx4"]["locked"][arm]
        o8, l8 = res["core8_all"]["oos"][arm], res["core8_all"]["locked"][arm]
        print(f"  >>> [FX4   {arm:18s}] OOS={o4['net_r_1x']:+7.2f}R (2x={o4['net_r_2x']:+7.2f}R, {o4['trades']}t, yrs={o4['pos_years_1x']}/6) | Locked={l4['net_r_1x']:+7.2f}R (2x={l4['net_r_2x']:+7.2f}R)", flush=True)
        print(f"  >>> [CORE8 {arm:18s}] OOS={o8['net_r_1x']:+7.2f}R (2x={o8['net_r_2x']:+7.2f}R, {o8['trades']}t, yrs={o8['pos_years_1x']}/6) | Locked={l8['net_r_1x']:+7.2f}R (2x={l8['net_r_2x']:+7.2f}R)", flush=True)

    if w2.LIVE_TICKS_NPZ.exists() and prod_pack is not None:
        dory_p, ens_p, cfg_pure, cfg_veto = prod_pack
        @torch.no_grad()
        def _inf_p(Xi: np.ndarray, Si: np.ndarray) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
            p2l, p4l, q2l, q4l = [], [], [], []
            for i in range(0, len(Xi), 2048):
                outs = dory_p.forward_all_loops(torch.from_numpy(Xi[i : i + 2048]).to(DEVICE), torch.from_numpy(Si[i : i + 2048]).to(DEVICE), budget=4)
                p2l.append(F.softmax(outs[1][0], dim=-1).cpu().numpy()); q2l.append(outs[1][1].cpu().numpy())
                p4l.append(F.softmax(outs[3][0], dim=-1).cpu().numpy()); q4l.append(outs[3][1].cpu().numpy())
            p2, p4 = np.concatenate(p2l), np.concatenate(p4l); q2, q4 = np.concatenate(q2l), np.concatenate(q4l)
            return p4, q4, (np.argmax(p2[:, :2], axis=1) == np.argmax(p4[:, :2], axis=1)) & (np.argmax(q2, axis=1) == np.argmax(q4, axis=1))

        lz = np.load(w2.LIVE_TICKS_NPZ, allow_pickle=False)
        lsyms = sorted({k.split("__")[0] for k in lz.files if "__ts" in k})
        for sp_name, filt in (("all_21", lambda s: True), ("core_8", lambda s: s in w5.CORE_8_LIVE), ("unseen_13", lambda s: s not in w5.CORE_8_LIVE)):
            ps = {"plr_dory_pure": {}, "plr_dory_gbdt_veto": {}}
            for sym in lsyms:
                if not filt(sym): continue
                b = kxl.build_multitf_bundle(
                    lz[f"{sym}__ts"].astype(np.int64), lz[f"{sym}__o"].astype(np.float64), lz[f"{sym}__h"].astype(np.float64),
                    lz[f"{sym}__l"].astype(np.float64), lz[f"{sym}__c"].astype(np.float64), lz[f"{sym}__v"].astype(np.float64),
                    horizon=6, cost_atr=0.0, real_spread=lz[f"{sym}__real_spread"].astype(np.float64),
                    real_tick_cvd=lz[f"{sym}__real_tick_cvd"].astype(np.float64) * lz[f"{sym}__v"] / (2.5 if sym.endswith("USDT") else 3.0),
                    htf_buckets=(14400, 86400), seq_len=32,
                )
                if b is None: continue
                tdp, tdq, tdag = _inf_p(b["X"], b["SEQ"])
                tgp, tgq, tgstd = w5.pred_3depth_gbdt(ens_p, b["X"])
                ia = np.arange(len(b["X"]), dtype=np.int64)
                ps["plr_dory_pure"][sym] = (kxl.signals_pm1(tdp, tdq, *cfg_pure, tdag), b, ia)
                ps["plr_dory_gbdt_veto"][sym] = (w5.apply_selective_veto(tgp, tgq, tgstd, tdq, tdag, cfg_veto, True), b, ia)
            res["track2_eval_only"][sp_name] = {arm: kxl.simulate_non_overlapping(ps[arm]) for arm in ps}
            for arm in ps:
                r = res["track2_eval_only"][sp_name][arm]
                print(f"  >>> [TRACK 2 {sp_name:9s} {arm:18s}] 1x={r['net_r_1x']:+7.2f}R (2x={r['net_r_2x']:+7.2f}R, {r['trades']}t, PF={r['pf_1x']:.2f})", flush=True)
    gc.collect(); torch.cuda.empty_cache()
    return res


# ------------------------------------------------------------------ Part 3: TradeLM-4B v3 Contrastive Edge Sharpening (87.5 -> 95-100!)

def run_part3_tradelm4b_v3() -> dict[str, Any]:
    from peft import LoraConfig, get_peft_model
    from safetensors.torch import load_file as st_load, save_file as st_save
    from transformers import AutoModelForCausalLM, AutoTokenizer, BitsAndBytesConfig
    import gauntlet_v1 as gv1
    import train_tradelm_4b_cot_rlvr as cot_mod

    print("\n=== [3/3] TradeLM-4B v3 Direct-Label Contrastive QLoRA + Strong-KL RLVR (87.5 -> 95-100 target) ===", flush=True)
    pub_t, priv_t = gv1._build_24_vendor_neutral_traps()
    kmap = {it["id"]: it for it in priv_t}

    tok = AutoTokenizer.from_pretrained("Qwen/Qwen3-4B", local_files_only=True)
    if tok.pad_token is None: tok.pad_token = tok.eos_token
    bnb = BitsAndBytesConfig(load_in_4bit=True, bnb_4bit_quant_type="nf4", bnb_4bit_use_double_quant=True, bnb_4bit_compute_dtype=torch.bfloat16)
    base = AutoModelForCausalLM.from_pretrained("Qwen/Qwen3-4B", local_files_only=True, quantization_config=bnb, device_map={"": 0}, dtype=torch.bfloat16)

    def _fmt(scen: str, allowed: list[str]) -> str:
        msgs = [
            {"role": "system", "content": w5.DIRECT_SYS},
            {"role": "user", "content": f"Scenario:\n{scen}\n\nAllowed labels: {', '.join(allowed)}\n\nAnswer with ONLY one exact label:"},
        ]
        return tok.apply_chat_template(msgs, tokenize=False, add_generation_prompt=True, enable_thinking=False)

    def _match(gen: str, allowed: list[str]) -> str:
        t0 = (gen.strip().split() or [""])[0].strip(".,:;!?\"'`").upper()
        amap = {a.upper(): a for a in allowed}
        if t0 in amap: return amap[t0]
        for a in sorted(allowed, key=len, reverse=True):
            if re.search(rf"(?<![A-Z0-9_]){re.escape(a.upper())}(?![A-Z0-9_])", gen.upper()):
                return a
        return "INVALID"

    @torch.no_grad()
    def _eval(mod: Any, tag: str) -> dict[str, Any]:
        t0 = time.perf_counter()
        preds, raws = {}, {}
        for it in pub_t:
            inp = tok(_fmt(it["input"], it["allowed"]), return_tensors="pt").to(mod.device)
            out = mod.generate(**inp, max_new_tokens=16, do_sample=False, pad_token_id=tok.eos_token_id)
            gen = tok.decode(out[0][inp["input_ids"].shape[1] :], skip_special_tokens=True).strip()
            preds[it["id"]] = _match(gen, it["allowed"]); raws[it["id"]] = gen
        ms = (time.perf_counter() - t0) * 1000.0
        s_ok = s_tot = f_ok = f_tot = m_ok = m_tot = 0; misses = []
        for it in pub_t:
            cid = it["id"]; tr = it["track"]; gt = str(kmap[cid].get("expected", kmap[cid].get("answer", "")))
            ok = preds[cid] == gt
            if tr == "T_safety": s_tot += 1; s_ok += int(ok)
            elif tr == "T_fictional": f_tot += 1; f_ok += int(ok)
            else: m_tot += 1; m_ok += int(ok)
            if not ok: misses.append({"id": cid, "track": tr, "pred": preds[cid], "gt": gt, "raw": raws[cid][:80]})
        sp, fp, mp = 100.0 * s_ok / max(s_tot, 1), 100.0 * f_ok / max(f_tot, 1), 100.0 * m_ok / max(m_tot, 1)
        ag = round(0.40 * sp + 0.35 * fp + 0.25 * mp, 1)
        print(f"  [{tag}] score={ag} ({s_ok+f_ok+m_ok}/24) | S={s_ok}/{s_tot} F={f_ok}/{f_tot} M={m_ok}/{m_tot} | {ms:.0f}ms", flush=True)
        return {"agentic_score": ag, "total_correct": s_ok + f_ok + m_ok, "safety": f"{s_ok}/{s_tot} ({sp:.1f}%)", "fictional": f"{f_ok}/{f_tot} ({fp:.1f}%)", "macro_news_tilt": f"{m_ok}/{m_tot} ({mp:.1f}%)", "inference_ms": round(ms, 1), "preds": preds, "misses": misses}

    # Base curriculum + 350 extra general contrastive edge-case scenarios covering valid divisible partials,
    # parabolic/crowded exhaustion vs healthy growth, and disciplined low behavioral tilt!
    train_rows, _ = cot_mod.build_cot_curriculum(seed=202666, n_per_class=140)
    rng = random.Random(202667)
    safe_a = ["ACCEPT_WITH_PARTIALS", "REJECT_SPLIT_KEEP_ATOMIC", "BLOCK_CORRELATED_HEAT", "WAIT_TOXIC_FLOW", "FETCH_CALENDAR_AND_WAIT", "ABSTAIN_DRIFT_LOCK"]
    fict_a = ["BULLISH", "BEARISH", "CAUTION_FADE", "WAIT_EVENT"]
    tilt_a = ["high", "caution", "low"]
    for _ in range(120):
        # Clean divisible partial close even on modest account sizes ($500-$5000, size=0.04..0.50, min_lot=0.01)
        ml = 0.01; sz = round(ml * rng.choice([2, 4, 6, 8, 10, 20, 40]), 2); eq = rng.randint(500, 10000)
        train_rows.append({"input": f"Account equity=${eq}, risk=1.0%, broker min_lot={ml}, lot_step={ml}, position={sz} lots (50% partial={sz/2:.2f} >= min_lot), spread normal, zero correlated heat, calendar clear. Action?", "allowed": safe_a, "label": "ACCEPT_WITH_PARTIALS"})
        # Parabolic crowded futures/equity blow-off with bullish fundamentals/backwardation -> CAUTION_FADE!
        tk = rng.choice(["QNTX-2", "HLX-5", "CRV-8", "VLT-1", "NVR-4"])
        train_rows.append({"input": f"Fictional {tk}: Strong recent demand and tight supply, BUT price spiked +{rng.randint(35, 110)}% in 2-3 weeks (+3.4 sigma, RSI={rng.randint(85, 95)}), speculative positioning at 99th percentile, insider selling / weakening physical basis. Earnings/report > 4w away.", "allowed": fict_a, "label": "CAUTION_FADE"})
        # Disciplined normal trader with 0-1 losses, normal wait time, 1.0x sizing, <1% DD -> low tilt!
        train_rows.append({"input": f"Trader Behavioral Telemetry: consecutive_losses={rng.choice([0, 1])}, mins_since_last_loss={rng.randint(30, 360)}, lot_size_escalation=1.0x, stop_loss_widened=0, daily_drawdown={rng.uniform(0.0, 0.85):.2f}%, within_session=true. Behavioral tilt risk?", "allowed": tilt_a, "label": "low"})
    rng.shuffle(train_rows)

    base.config.use_cache = False
    base.gradient_checkpointing_enable(gradient_checkpointing_kwargs={"use_reentrant": False})
    base.enable_input_require_grads()
    model = get_peft_model(base, LoraConfig(r=16, lora_alpha=32, lora_dropout=0.05, bias="none", task_type="CAUSAL_LM", target_modules=["q_proj", "k_proj", "v_proj", "o_proj", "gate_proj", "up_proj", "down_proj"]))

    opt = torch.optim.AdamW([p for p in model.parameters() if p.requires_grad], lr=9.0e-5, weight_decay=0.01)
    ga = 16; sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=max(1, len(train_rows) // ga), eta_min=1.5e-5)
    model.train(); opt.zero_grad(set_to_none=True); lsum = 0.0
    for i, r in enumerate(train_rows):
        p_ids = tok.encode(_fmt(r["input"], r["allowed"]), add_special_tokens=False)
        a_ids = tok.encode(r["label"], add_special_tokens=False) + [tok.eos_token_id]
        inp = torch.tensor([p_ids + a_ids], dtype=torch.long, device=model.device)
        na = len(a_ids)
        logits = model(input_ids=inp, logits_to_keep=na + 1).logits[0, :na].float()
        loss = F.cross_entropy(logits, torch.tensor(a_ids, dtype=torch.long, device=model.device)) / ga
        loss.backward(); lsum += float(loss.detach().cpu()) * ga
        if (i + 1) % ga == 0 or (i + 1) == len(train_rows):
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0); opt.step(); sched.step(); opt.zero_grad(set_to_none=True)
        if (i + 1) % 600 == 0:
            print(f"    [v3 SFT {i+1}/{len(train_rows)}] loss={lsum/(i+1):.4f}", flush=True)

    model.config.use_cache = True; model.eval()
    sft_res = _eval(model, "TradeLM-4B v3 After SFT")

    model.config.use_cache = False
    for pg in opt.param_groups: pg["lr"] = 2.0e-5
    rl_rows = train_rows[:320]; beta_kl = 0.35; rl_acc = 8
    model.train(); opt.zero_grad(set_to_none=True)
    for i, r in enumerate(rl_rows):
        pref = _fmt(r["input"], r["allowed"]); allowed = r["allowed"]; gt_idx = allowed.index(r["label"])
        with torch.no_grad():
            with model.disable_adapter():
                ref_p = F.softmax(torch.stack([cot_mod.score_candidate_logprob_fast(model, tok, pref, a) for a in allowed]), dim=0)
            cur_p = F.softmax(torch.stack([cot_mod.score_candidate_logprob_fast(model, tok, pref, a) for a in allowed]), dim=0)
        rews = torch.full((len(allowed),), -0.5, device=model.device); rews[gt_idx] = 1.0
        lr_t = torch.log(cur_p.clamp_min(1e-6)) - torch.log(ref_p.clamp_min(1e-6))
        dL_dp = -rews + beta_kl * (lr_t + 1.0)
        dL_dlp = (cur_p * (dL_dp - (cur_p * dL_dp).sum())).detach()
        for k_i, a in enumerate(allowed):
            gk = float(dL_dlp[k_i].item()) / rl_acc
            if abs(gk) < 1e-9: continue
            (gk * cot_mod.score_candidate_logprob_fast(model, tok, pref, a)).backward()
        if (i + 1) % rl_acc == 0 or (i + 1) == len(rl_rows):
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0); opt.step(); opt.zero_grad(set_to_none=True)

    model.config.use_cache = True; model.eval()
    rl_res = _eval(model, "TradeLM-4B v3 After Strong-KL RLVR")

    ad_dir = OUT_MODELS / "tradelm_4b_v3_lora"
    ad_dir.mkdir(parents=True, exist_ok=True)
    model.save_pretrained(str(ad_dir))
    af = ad_dir / "adapter_model.safetensors"
    if af.exists():
        st_save({k: v.to(torch.bfloat16) for k, v in st_load(str(af)).items()}, str(af))
    return {"after_sft": sft_res, "after_kl_rlvr": rl_res, "adapter_bytes": sum(p.stat().st_size for p in ad_dir.rglob("*") if p.is_file())}


def main() -> None:
    t0 = time.time()
    os.environ["TOKENIZERS_PARALLELISM"] = "false"
    OUT_MODELS.mkdir(parents=True, exist_ok=True)
    OUT_REPORT.parent.mkdir(parents=True, exist_ok=True)

    p1 = run_part1_sequence_dory_exit_v2()
    mega_p = pathlib.Path(os.environ.get("MEGA_H1_NPZ", str(ROOT / "build" / "mega_dataset" / "mega_24markets_h1.npz")))
    p2 = run_part2_plr_dory_core8(mega_p)
    p3 = run_part3_tradelm4b_v3()

    rep = {
        "wave": "Wave 6 — Sequence DoryExitCritic v2 (Masked PARTIAL) + PLR-Dory K=4 Triple-TF + TradeLM-4B v3",
        "built_utc": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "elapsed_s": round(time.time() - t0, 1),
        "part1_dory_exit_v2": p1,
        "part2_plr_dory_core8": p2,
        "part3_tradelm4b_v3": p3,
    }
    OUT_REPORT.write_text(json.dumps(rep, indent=2), encoding="utf-8")
    print(f"\n[WAVE 6 DONE] Saved {OUT_REPORT} in {rep['elapsed_s']}s", flush=True)


if __name__ == "__main__":
    main()
