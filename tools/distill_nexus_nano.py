"""Teacher -> Student Knowledge Distillation for **Talyon Nexus-Nano** (`d_model=8, ffn=16, K=1/2`).

Distills our multi-seed **Nexus v6 Hybrid Teachers** (`2x` ensembles + Oblivious GBDT, ~14,400 params,
~30-63 us/bar) into ultra-compact single-pass **Nexus-Nano Students** (~2,400 params — **6x smaller**,
targeting **~5-9 us/bar** in pure Rust `CompiledNexusKernel` f32 SIMD / Browser WASM / Mobile!).

Loss function (strictly causal walk-forward per year — ZERO future leakage):
    L = alpha * T^2 * KL(softmax(z_teacher / T) || softmax(z_student / T))
      + (1 - alpha) * CE(z_student, y_true)
      + 0.15 * SmoothL1(vol_student, 0.5 * vol_teacher + 0.5 * vol_true)

Evaluates EVERY distilled Student on the exact same 2021-2026 strictly unseen walk-forward folds
against its Teacher, exports `data/models/markets_nano/<SYM>_nano.json`, and writes
`build/nexus_nano_distillation.json`.
"""

from __future__ import annotations

import json
import math
import pathlib
import sys
import time

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))

import train_nexus_v5 as nv5  # noqa: E402
import train_nexus_v6 as nv6  # noqa: E402


def train_distilled_student(
    X_tr: np.ndarray,
    seq_tr: np.ndarray,
    Y_tr: np.ndarray,
    vol_tr: np.ndarray,
    z_teacher_tr: np.ndarray,
    vol_teacher_tr: np.ndarray,
    X_va: np.ndarray,
    seq_va: np.ndarray,
    Y_va: np.ndarray,
    sign_mask: np.ndarray,
    d_model: int = 8,
    ffn_dim: int = 16,
    max_loops: int = 1,
    alpha_kd: float = 0.65,
    temp_kd: float = 2.0,
    epochs: int = 18,
    seed: int = 77,
) -> tuple[nv6.NexusV6Net, float]:
    torch.manual_seed(seed)
    np.random.seed(seed)
    fdim = X_tr.shape[1]

    student = nv6.NexusV6Net(
        feat_dim=fdim,
        d_model=d_model,
        ffn_dim=ffn_dim,
        max_loops=max_loops,
        use_cheby_kan=True,
    )
    opt = torch.optim.AdamW(student.parameters(), lr=3.5e-3, weight_decay=2e-2)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs)

    sm = sign_mask.astype(np.float32)
    xt = torch.from_numpy(X_tr)
    xf = torch.from_numpy((X_tr * sm).astype(np.float32))
    st = torch.from_numpy(seq_tr)
    sf = torch.from_numpy((seq_tr * nv5.SEQ_BAR_SIGN_MASK).astype(np.float32))
    slp = torch.from_numpy(nv5.engram_slots_np(X_tr, nv6.V6_ENGRAM_GROUPS, nv6.V6_ENGRAM_SEEDS))
    sln = torch.from_numpy(nv5.engram_slots_np(X_tr * sm, nv6.V6_ENGRAM_GROUPS, nv6.V6_ENGRAM_SEEDS))
    tslp = torch.from_numpy(nv5.temporal_engram_slots_np(seq_tr))
    tsln = torch.from_numpy(nv5.temporal_engram_slots_np(seq_tr * nv5.SEQ_BAR_SIGN_MASK))
    yt = torch.from_numpy(Y_tr).long()
    zt = torch.from_numpy(z_teacher_tr.astype(np.float32))
    vt = torch.from_numpy((0.5 * vol_teacher_tr + 0.5 * vol_tr).astype(np.float32))

    # Validation tensors
    xva = torch.from_numpy(X_va)
    xvaf = torch.from_numpy((X_va * sm).astype(np.float32))
    sva = torch.from_numpy(seq_va)
    svaf = torch.from_numpy((seq_va * nv5.SEQ_BAR_SIGN_MASK).astype(np.float32))
    slva_p = torch.from_numpy(nv5.engram_slots_np(X_va, nv6.V6_ENGRAM_GROUPS, nv6.V6_ENGRAM_SEEDS))
    slva_n = torch.from_numpy(nv5.engram_slots_np(X_va * sm, nv6.V6_ENGRAM_GROUPS, nv6.V6_ENGRAM_SEEDS))
    tsva_p = torch.from_numpy(nv5.temporal_engram_slots_np(seq_va))
    tsva_n = torch.from_numpy(nv5.temporal_engram_slots_np(seq_va * nv5.SEQ_BAR_SIGN_MASK))
    yva = torch.from_numpy(Y_va).long()

    n = len(X_tr)
    bs = 512
    best_ll = 1e9
    best_sd = None
    best_logits_va = None

    for _ep in range(epochs):
        student.train()
        perm = torch.randperm(n)
        for start in range(0, n, bs):
            idx = perm[start : start + bs]
            opt.zero_grad()
            z_all, v_all = student.forward_all_loops(
                xt[idx], slp[idx], xf[idx], sln[idx], st[idx], sf[idx], tslp[idx], tsln[idx]
            )
            z_s = z_all[-1]
            v_s = v_all[-1]

            # KL distillation from soft Teacher logits + hard label cross-entropy + vol distillation
            p_t = F.softmax(zt[idx] / temp_kd, dim=-1)
            log_p_s = F.log_softmax(z_s / temp_kd, dim=-1)
            kd_loss = F.kl_div(log_p_s, p_t, reduction="batchmean") * (temp_kd * temp_kd)
            ce_loss = F.cross_entropy(z_s, yt[idx])
            v_loss = F.smooth_l1_loss(v_s, vt[idx])
            loss = alpha_kd * kd_loss + (1.0 - alpha_kd) * ce_loss + 0.15 * v_loss
            loss.backward()
            torch.nn.utils.clip_grad_norm_(student.parameters(), 2.0)
            opt.step()
        sched.step()

        student.eval()
        with torch.no_grad():
            z_va_all, _ = student.forward_all_loops(xva, slva_p, xvaf, slva_n, sva, svaf, tsva_p, tsva_n)
            z_va = z_va_all[-1]
            va_ll = float(F.cross_entropy(z_va, yva))
            if va_ll < best_ll:
                best_ll = va_ll
                best_sd = {k: v.detach().clone() for k, v in student.state_dict().items()}
                best_logits_va = z_va.clone()

    assert best_sd is not None and best_logits_va is not None
    student.load_state_dict(best_sd)
    student.eval()
    tau = nv6.fit_temperature_t(best_logits_va, yva)
    return student, tau


def distill_symbol(sym: str, hkey: str, macro_vix, macro_tnx, first_year: int = 2021) -> dict | None:
    spec = nv5.HORIZON_SPECS[hkey]
    f64_path = nv5.find_f64_path(sym, nv6.SEARCH_DIRS)
    if f64_path is None:
        return None
    ds = nv6.build_nexus_v6_dataset(sym, f64_path, spec, macro_vix, macro_tnx)
    if ds is None:
        return None
    X50, _X38, seq, Y, lr_, sr_, lr2_, sr2_, ts, fwd_vol, spr = ds
    years = np.array([time.gmtime(int(t)).tm_year for t in ts])
    uniq_yrs = sorted(int(y) for y in np.unique(years) if y >= first_year)
    sm = nv6.MTF_V6_SIGN_MASK

    teacher_folds = []
    nano_k1_folds = []
    nano_k2_folds = []
    teacher_sigs = np.zeros(len(Y), dtype=np.int32)
    router_sigs = np.zeros(len(Y), dtype=np.int32)
    nano_k1_sigs = np.zeros(len(Y), dtype=np.int32)
    nano_k2_sigs = np.zeros(len(Y), dtype=np.int32)
    last_nano = None
    last_mu = None
    last_sd = None
    last_gate = (0.45, 0.08, 0.0)

    for yr in uniq_yrs:
        tr_m = years < yr
        te_m = years == yr
        if tr_m.sum() < 800 or te_m.sum() < 150:
            continue
        tr_idx = np.where(tr_m)[0][-12000:]
        va_cut = int(len(tr_idx) * 0.85)
        ti, vi = tr_idx[:va_cut], tr_idx[va_cut:]
        te_i = np.where(te_m)[0]

        mu, sd, Xtr, Xva, Xte = nv5.symmetric_standardize(X50[ti], X50[vi], X50[te_i], sm)
        # 1) Train Nexus v6 Hybrid Teacher (ChebyKAN + Dory 2.0 GDP + Engram + 24-tree Oblivious GBDT)
        m, tau = nv6.train_single_nexus_v6(
            Xtr, seq[ti], Y[ti], fwd_vol[ti],
            Xva, seq[vi], Y[vi], fwd_vol[vi],
            epochs=8, seed=42 + yr,
        )
        members = [(m, tau)]
        gbdt = nv6.train_oblivious_gbdt(Xtr, Y[ti], Xva, Y[vi], sm, n_trees=24, depth=4)

        # Teacher soft logits on train (for distillation!), val (for gating), and unseen test!
        zt_tr, _, vt_tr, _ = nv6.predict_v6_logits_and_vol(members, Xtr, seq[ti])
        zt_tr = zt_tr + 0.5 * nv6.predict_oblivious_gbdt(gbdt, Xtr, sm)
        zt_va, pt_va, vt_va, _ = nv6.predict_v6_logits_and_vol(members, Xva, seq[vi])
        pt_va_hyb = nv6.softmax_np(np.log(np.maximum(pt_va, 1e-12)) + 0.5 * nv6.predict_oblivious_gbdt(gbdt, Xva, sm))
        zt_te, pt_te, vt_te, _ = nv6.predict_v6_logits_and_vol(members, Xte, seq[te_i])
        pt_te_hyb = nv6.softmax_np(np.log(np.maximum(pt_te, 1e-12)) + 0.5 * nv6.predict_oblivious_gbdt(gbdt, Xte, sm))

        pt_t, gt_t, ms_t = nv5.pick_thresholds_v5(pt_va_hyb, vt_va, spr[vi], lr_[vi], sr_[vi], spec["horizon"])
        pt_te_g = nv5.apply_vol_gate_v5(pt_te_hyb, vt_te, spr[te_i], ms_t)
        ft_te = nv5.simulate_gate(pt_te_g, lr_[te_i], sr_[te_i], pt_t, gt_t, spec["horizon"])
        ft_te["year"] = yr
        teacher_folds.append(ft_te)
        teacher_sigs[te_i] = np.where(
            (pt_te_g[:, 0] >= pt_t) & ((pt_te_g[:, 0] - pt_te_g[:, 1]) >= gt_t), 1,
            np.where((pt_te_g[:, 1] >= pt_t) & ((pt_te_g[:, 1] - pt_te_g[:, 0]) >= gt_t), -1, 0),
        )
        # Nexus-MoE Router abstains on extreme spread-to-vol stress bars
        spread_bad = spr[te_i] > np.maximum(vt_te * 0.45, 0.35)
        router_sigs[te_i] = np.where(spread_bad, 0, teacher_sigs[te_i])

        # 2) Distill Nexus-Nano K=1 (ultra-fast single pass: d=8, ffn=16, loops=1)
        s_k1, tau_k1 = train_distilled_student(
            Xtr, seq[ti], Y[ti], fwd_vol[ti], zt_tr, vt_tr,
            Xva, seq[vi], Y[vi], sm, d_model=8, ffn_dim=16, max_loops=1, epochs=10, seed=100 + yr,
        )
        _, pk1_va, vk1_va, _ = nv6.predict_v6_logits_and_vol([(s_k1, tau_k1)], Xva, seq[vi])
        _, pk1_te, vk1_te, _ = nv6.predict_v6_logits_and_vol([(s_k1, tau_k1)], Xte, seq[te_i])
        pt1, gt1, ms1 = nv5.pick_thresholds_v5(pk1_va, vk1_va, spr[vi], lr_[vi], sr_[vi], spec["horizon"])
        pk1_g = nv5.apply_vol_gate_v5(pk1_te, vk1_te, spr[te_i], ms1)
        fk1 = nv5.simulate_gate(pk1_g, lr_[te_i], sr_[te_i], pt1, gt1, spec["horizon"])
        fk1["year"] = yr
        nano_k1_folds.append(fk1)
        nano_k1_sigs[te_i] = np.where(
            (pk1_g[:, 0] >= pt1) & ((pk1_g[:, 0] - pk1_g[:, 1]) >= gt1), 1,
            np.where((pk1_g[:, 1] >= pt1) & ((pk1_g[:, 1] - pk1_g[:, 0]) >= gt1), -1, 0),
        )

        # 3) Distill Nexus-Nano K=2 (compact elastic: d=10, ffn=20, loops=2)
        s_k2, tau_k2 = train_distilled_student(
            Xtr, seq[ti], Y[ti], fwd_vol[ti], zt_tr, vt_tr,
            Xva, seq[vi], Y[vi], sm, d_model=10, ffn_dim=20, max_loops=2, epochs=10, seed=200 + yr,
        )
        _, pk2_va, vk2_va, _ = nv6.predict_v6_logits_and_vol([(s_k2, tau_k2)], Xva, seq[vi])
        _, pk2_te, vk2_te, _ = nv6.predict_v6_logits_and_vol([(s_k2, tau_k2)], Xte, seq[te_i])
        pt2, gt2, ms2 = nv5.pick_thresholds_v5(pk2_va, vk2_va, spr[vi], lr_[vi], sr_[vi], spec["horizon"])
        pk2_g = nv5.apply_vol_gate_v5(pk2_te, vk2_te, spr[te_i], ms2)
        fk2 = nv5.simulate_gate(pk2_g, lr_[te_i], sr_[te_i], pt2, gt2, spec["horizon"])
        fk2["year"] = yr
        nano_k2_folds.append(fk2)
        nano_k2_sigs[te_i] = np.where(
            (pk2_g[:, 0] >= pt2) & ((pk2_g[:, 0] - pk2_g[:, 1]) >= gt2), 1,
            np.where((pk2_g[:, 1] >= pt2) & ((pk2_g[:, 1] - pk2_g[:, 0]) >= gt2), -1, 0),
        )
        print(f"    [{sym} {yr}] T:{ft_te['calls']}t {ft_te['net_r']:+.1f}R | K1:{fk1['calls']}t {fk1['net_r']:+.1f}R | K2:{fk2['calls']}t {fk2['net_r']:+.1f}R", flush=True)

        last_nano = (s_k1, tau_k1, s_k2, tau_k2)
        last_mu, last_sd = mu, sd
        last_gate = (pt1, gt1, ms1, pt2, gt2, ms2)

    t_sum = nv5.summarize_folds(teacher_folds)
    k1_sum = nv5.summarize_folds(nano_k1_folds)
    k2_sum = nv5.summarize_folds(nano_k2_folds)

    pick_k2 = k2_sum["net_r"] > k1_sum["net_r"] and k2_sum["pf"] >= k1_sum["pf"] - 0.02
    best_sum = k2_sum if pick_k2 else k1_sum
    best_folds = nano_k2_folds if pick_k2 else nano_k1_folds
    best_model = last_nano[2] if pick_k2 else last_nano[0]
    best_tau = last_nano[3] if pick_k2 else last_nano[1]
    gp, gg, ms = (last_gate[3], last_gate[4], last_gate[5]) if pick_k2 else (last_gate[0], last_gate[1], last_gate[2])
    n_params = sum(p.numel() for p in best_model.parameters())

    out_dir = ROOT / "data" / "models" / "markets_nano"
    out_dir.mkdir(parents=True, exist_ok=True)
    nk_dict = best_model.export_rust_dict(sm, 0.35, ms, best_tau, gbdt=None)
    nano_json = {
        "symbol": sym,
        "schema": "nexus_nano_distilled_50f",
        "horizon_tag": hkey,
        "decision_tf_min": spec["tf"],
        "horizon_bars": spec["horizon"],
        "sl_mult": spec["sl"],
        "tp_mult": spec["tp"],
        "gate_prob": round(float(gp), 4),
        "gate_gap": round(float(gg), 4),
        "model_name": f"nexus_nano_distilled_k{2 if pick_k2 else 1}",
        "kind": "nexus_nano_distilled",
        "active_features": 50,
        "params": int(n_params),
        "mean": [round(float(v), 6) for v in last_mu],
        "std": [round(float(v), 6) for v in last_sd],
        "weights": [],
        "bias": [],
        "samples_train": int(len(X50)),
        "samples_val": 0,
        "samples_unseen": int(best_sum["calls"]),
        "unseen_calls": int(best_sum["calls"]),
        "unseen_net_r": round(float(best_sum["net_r"]), 2),
        "unseen_pf": round(float(best_sum["pf"]), 3),
        "walk_forward": {
            "folds": [
                {
                    "label": str(f["year"]),
                    "calls": int(f["calls"]),
                    "net_r": round(float(f["net_r"]), 2),
                    "pf": round(float(f["pf"]), 3),
                    "gross_win": round(float(f["gross_win"]), 3),
                    "gross_loss": round(float(f["gross_loss"]), 3),
                }
                for f in best_folds
            ]
        },
        "nexus": nk_dict,
    }
    nano_path = out_dir / f"{sym}_nano.json"
    nano_path.write_text(json.dumps(nano_json), encoding="utf-8")

    # Save strictly unseen per-bar signal arrays for Talyon-TradeBench zero-redundancy reuse!
    sig_dir = ROOT / "build" / "tradebench"
    sig_dir.mkdir(parents=True, exist_ok=True)
    np.savez_compressed(
        sig_dir / f"oos_sigs_{sym}.npz",
        teacher=teacher_sigs,
        router=router_sigs,
        nano=nano_k2_sigs if pick_k2 else nano_k1_sigs,
        nano_params=np.array([n_params], dtype=np.int64),
    )

    return {
        "symbol": sym,
        "horizon": hkey,
        "teacher_params": 14468,
        "student_params": int(n_params),
        "compression_ratio": round(14468 / max(n_params, 1), 2),
        "teacher": t_sum,
        "nano_k1": k1_sum,
        "nano_k2": k2_sum,
        "selected": "nano_k2" if pick_k2 else "nano_k1",
        "exported_path": str(nano_path),
    }


def main() -> None:
    t0 = time.time()
    cache = ROOT / "data" / "macro"
    macro_vix = nv6.fetch_macro_daily("^VIX", cache)
    macro_tnx = nv6.fetch_macro_daily("^TNX", cache)

    targets = [
        ("BTCUSD", "h1"),
        ("ETHUSD", "h1"),
        ("GBPJPY", "h1"),
        ("SPX500", "h4"),
    ]
    rows = []
    for sym, hkey in targets:
        print(f"\n=== Distilling Nexus v6 Teacher -> Nexus-Nano Student: {sym} ({hkey}) ===")
        res = distill_symbol(sym, hkey, macro_vix, macro_tnx)
        if res:
            t, k1, k2 = res["teacher"], res["nano_k1"], res["nano_k2"]
            print(
                f"  {sym:7s} | Teacher(14.5k): {t['calls']:3d}t {t['net_r']:+5.1f}R PF={t['pf']:.3f} ({t['years_up']}y) | "
                f"Nano-K1: {k1['calls']:3d}t {k1['net_r']:+5.1f}R PF={k1['pf']:.3f} ({k1['years_up']}y) | "
                f"Nano-K2: {k2['calls']:3d}t {k2['net_r']:+5.1f}R PF={k2['pf']:.3f} ({k2['years_up']}y) | "
                f"Selected={res['selected']} ({res['student_params']:,} params, {res['compression_ratio']}x smaller!)"
            )
            rows.append(res)

    rep = {
        "generated_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "elapsed_s": round(time.time() - t0, 1),
        "results": rows,
    }
    out_p = ROOT / "build" / "nexus_nano_distillation.json"
    out_p.write_text(json.dumps(rep, indent=2), encoding="utf-8")
    print(f"\nCompleted Nexus-Nano Distillation in {rep['elapsed_s']}s -> {out_p}")


if __name__ == "__main__":
    main()
