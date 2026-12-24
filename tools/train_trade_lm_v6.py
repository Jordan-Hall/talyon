#!/usr/bin/env python3
"""Train Talyon TradeLM v6 — Scaled-Up Subword BPE + Per-Row INT8 Quantized Dory 2.0 + Engram LLM.

Scales up from TradeLM v5 (`D=192 -> 224, FFN=384 -> 448, CTX=112 -> 128, Vocab 1150 -> 1450,
Engram 512 -> 768`, ~1.35M params compressed via Per-Row INT8 to ~2.0 MB for Browser WASM & Mobile!)
and adds 5 new grounded reasoning domains:
  - Official FRED Macro Regime (`T10Y2Y`, `FEDFUNDS`, `BAMLH0A0HYM2`, `VIXCLS`)
  - Unified Nexus-MoE Router Specialist Attribution & Abstain/Cash Guard
  - Behavioral TiltGuard AI Coaching & Micro-to-$5K Account Sizing
  - Dynamic TailRisk, ExecCost & NewsPulse Event Impact
  - Deterministic Strategy -> Pine Script v5 / Rust & Talyon-TradeBench Q&A
"""
from __future__ import annotations

import json
import random
import shutil
import sys
import time
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

torch.set_num_threads(6)

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import train_trade_lm_v5 as v5  # noqa: E402

OUT = ROOT / "data" / "models" / "trade_lm.json"
WEB_OUT = ROOT / "web" / "public" / "models" / "trade_lm.json"
PARITY_OUT = ROOT / "data" / "models" / "_trade_lm_parity.json"

D = 224
FFN = 448
CTX = 128
N_HEADS = 4
LOOPS = 4
ENGRAM_SIZE = 768
TARGET_VOCAB = 1450

EXTRA_V6_QA = [
    ("how does the fred macro regime model work",
     "macro regime classifies official federal reserve t10y2y yield curve fed funds unemployment and vix into risk on expansion reflation stagflation or credit stress deflation and scales portfolio heat automatically"),
    ("what does an inverted 10y 2y yield curve signal",
     "a negative t10y2y yield spread signals tight monetary policy and elevated recession risk when paired with rising high yield credit spreads talyon cuts correlated portfolio heat and favors defensive sizing"),
    ("what are high yield credit spreads telling traders",
     "widening baml high yield credit spreads signal institutional funding stress and rising equity tail correlation requiring smaller risk per trade and tighter regime flip exits"),
    ("how does the nexus moe router choose specialists",
     "nexus moe router encodes volatility trend efficiency spread toxicity fred macro and drift health into sparse top k gates routing each symbol to native nexus v6 zero shot peer macro futures l2 hft cross sectional ranker or abstain cash"),
    ("why did the nexus moe router output wait",
     "the abstain cash expert takes control whenever no specialist passes the unseen evidence gate live drift guard trips spreads widen past atr thresholds or l2 orderbook flow turns toxic"),
    ("what is nexus nano distillation",
     "nexus nano distills multi seed nexus v6 hybrid teachers into ultra compact single pass students using kl divergence and qlike volatility matching delivering sub 10 microsecond edge inference"),
    ("how does tilt guard prevent revenge trading",
     "tilt guard monitors loss streak minutes since last loss lot size escalation stop widening and daily drawdown locking size or recommending a cooldown before emotional overtrading blows the account"),
    ("how does dynamic tail risk sizing protect portfolios",
     "dynamic tail risk forecasts 5 day worst drop severity and cross asset correlation spikes scaling down correlated portfolio heat before panic liquidations hit btc eth and equities together"),
    ("when should i use maker limit vs taker market orders",
     "exec cost forecasts next bar spread and liquidity recommending maker limit in calm ranges to save fees taker market on clean tight breakouts and wait liquidity during spread shocks"),
    ("how does news pulse score breaking headlines",
     "news pulse encodes earnings cpi fomc and sec 8k headlines locally into bullish bearish neutral probabilities volatility shock risk and expected impact half life in milliseconds"),
    ("how should i trade a 50 or 100 dollar account",
     "on micro accounts below 250 dollars cap risk strictly obey minimum 0.01 lot checks skip splits when only one atomic lot fits and rely on clean stop loss take profit plus ai regime flip exits"),
    ("how should i take partials and trail runners on a 1000 or 5000 account",
     "when position size covers multiple lot steps scale out 50 percent at tp1 structure front run move stop to breakeven and trail the runner behind confirmed 3 bar swings or bellman ai continuation value"),
    ("how does talyon tradebench evaluate models honestly",
     "tradebench mirrors nvidia nemo evaluator using strictly causal walk forward unseen folds 1x and 2x spread stress paired bootstrap confidence intervals exact mcnemar tests and edge latency scoring"),
    ("how do i turn an ai signal into deterministic pine script",
     "every verified rule exports deterministic pine script v5 and rust predicates with swing anchored stops opposing structure tp1 breakeven and structural trailing with zero black box drift"),
]


def build_v6_extra_scenarios() -> tuple[list[str], list[str]]:
    rng = random.Random(2026)
    train_lines, val_lines = [], []

    syms_tr = ["btcusd", "ethusd", "gbpjpy", "audusd", "spx500", "ym_f", "rty_f", "msft", "nvda"]
    syms_va = ["solusd", "linkusd", "cadjpy", "nzdusd", "xli", "crm", "amzn"]
    for syms, bucket in [(syms_tr, train_lines), (syms_va, val_lines)]:
        for sym in syms:
            for action, primary, regime, abstain_tag, resp in [
                ("buy", "native_market_v6", "clean_trend", "low",
                 "routed long via verified native nexus v6 specialist in clean trend low abstain risk use standard vol targeted sizing with structure stop"),
                ("sell", "native_market_v6", "high_vol_breakout", "low",
                 "routed short via verified native nexus v6 specialist in breakout regime trim size for elevated volatility and enforce regime flip exit"),
                ("buy", "zero_shot_peer", "clean_trend", "low",
                 "routed long via verified zero shot peer specialist use conservative half size and monitor live drift guard closely"),
                ("wait", "abstain_cash", "toxic_l2_flow", "high",
                 "routed to abstain cash because l2 orderbook flow is toxic pause entries until adverse selection subsides"),
                ("wait", "abstain_cash", "wide_spread_illiquid", "high",
                 "routed to abstain cash due to wide spreads relative to atr wait for tighter liquidity before entering"),
                ("wait", "abstain_cash", "high_vol_chop", "high",
                 "routed to abstain cash in high volatility chop preserve capital until edge gap clears the evidence gate"),
            ]:
                bucket.append(
                    f"ctx route {sym} action {action} primary {primary} regime {regime} abstain {abstain_tag} q summarize routed trade decision and risk a {resp} end"
                )

    for reg, yc, vix, hy, resp in [
        ("risk_on_expansion", "positive", "low", "tight",
         "fred macro risk on expansion positive yield curve low vix and tight credit spreads allow full correlated portfolio heat"),
        ("reflation", "steep", "normal", "tight",
         "fred macro reflation steepening yields and solid growth favor trend following equities futures and cyclical leaders at 90 percent heat"),
        ("stagflation", "flat", "elevated", "widening",
         "fred macro stagflation sticky rates with elevated volatility cut portfolio heat to 70 percent and prefer selective high conviction setups"),
        ("credit_stress_deflation", "inverted", "high", "wide",
         "fred macro credit stress inverted curve high vix and wide credit spreads cut portfolio heat to 50 percent protect capital and prioritize defensive exits"),
    ]:
        train_lines.append(f"ctx macro regime {reg} curve {yc} vix {vix} credit {hy} q analyze macro regime a {resp} end")
        val_lines.append(f"ctx macro regime {reg} curve {yc} vix {vix} credit {hy} q explain fred macro stance a {resp} end")

    for lvl, streak, esc, dd, resp in [
        ("low", "0", "1.0x", "normal", "disciplined execution state no tilt detected follow standard vol targeted risk and checklist"),
        ("caution", "2", "1.5x", "elevated", "caution emotional tilt rising after consecutive losses cut position size in half and take a 15 minute pause"),
        ("high", "4", "2.5x", "critical", "high revenge trading tilt detected lock trading for 45 minutes never escalate lot size or widen stops after losses"),
    ]:
        train_lines.append(f"ctx tilt level {lvl} streak {streak} lot_scale {esc} dd {dd} q check trading discipline a {resp} end")
        val_lines.append(f"ctx tilt level {lvl} streak {streak} lot_scale {esc} dd {dd} q am i tilting a {resp} end")

    rng.shuffle(train_lines)
    return train_lines, val_lines


def main() -> None:
    t0 = time.time()
    qa_txts, ctrl_tr, ctrl_va, co_tr, co_va, fut_tr, fut_va = v5.build_v5_datasets()
    v6_qa_txts = [f"q {q} a {a} end" for q, a in EXTRA_V6_QA]
    v6_tr, v6_va = build_v6_extra_scenarios()

    all_qa = qa_txts + v6_qa_txts
    bpe_corpus = all_qa * 8 + ctrl_tr + co_tr + fut_tr + v6_tr * 2
    bpe = v5.SubwordBpe.train(bpe_corpus, target_vocab=TARGET_VOCAB)
    V = len(bpe.vocab)
    print(f"TradeLM v6 Subword BPE: vocab={V}, merges={len(bpe.merges)}", flush=True)
    for ut in v5.UNSEEN_COMPANIES + v5.UNSEEN_FUTURES:
        assert bpe.decode(bpe.encode(ut)) == ut

    samples = []

    def add_supervised(lines: list[str], sep: str, repeat: int = 1):
        for line in lines:
            if sep not in line:
                continue
            pr, ans = line.split(sep, 1)
            pr_ids = bpe.encode(pr + sep.rstrip())
            ans_ids = bpe.encode(ans)
            full = pr_ids + ans_ids
            for t in range(len(pr_ids), len(full)):
                c = full[max(0, t - CTX) : t]
                for _ in range(repeat):
                    samples.append((c, full[t]))

    add_supervised(all_qa, " a ", repeat=3)
    add_supervised(ctrl_tr, " act ", repeat=1)
    add_supervised(co_tr, " a ", repeat=1)
    add_supervised(fut_tr, " a ", repeat=2)
    add_supervised(v6_tr, " a ", repeat=2)

    N = len(samples)
    max_L = max(len(c) for c, _ in samples)
    ctx_arr = np.zeros((N, max_L), dtype=np.int64)
    len_arr = np.zeros(N, dtype=np.int64)
    y_arr = np.zeros(N, dtype=np.int64)
    s2_arr = np.zeros(N, dtype=np.int64)
    s3_arr = np.zeros(N, dtype=np.int64)
    s4_arr = np.zeros(N, dtype=np.int64)
    h3_arr = np.zeros(N, dtype=bool)
    h4_arr = np.zeros(N, dtype=bool)

    for i, (c, y) in enumerate(samples):
        L = len(c)
        ctx_arr[i, :L] = c
        len_arr[i] = L
        y_arr[i] = y
        if L >= 2: s2_arr[i] = v5._engram_hash_py(c[-2:], 131, ENGRAM_SIZE)
        if L >= 3: s3_arr[i] = v5._engram_hash_py(c[-3:], 257, ENGRAM_SIZE); h3_arr[i] = True
        if L >= 4: s4_arr[i] = v5._engram_hash_py(c[-4:], 521, ENGRAM_SIZE); h4_arr[i] = True

    ctx_t = torch.from_numpy(ctx_arr)
    len_t = torch.from_numpy(len_arr)
    y_t = torch.from_numpy(y_arr)
    s2_t = torch.from_numpy(s2_arr)
    s3_t = torch.from_numpy(s3_arr)
    s4_t = torch.from_numpy(s4_arr)
    h3_t = torch.from_numpy(h3_arr)
    h4_t = torch.from_numpy(h4_arr)

    torch.manual_seed(66)
    model = v5.TradeLmV5(
        vocab_size=V, d=D, ffn=FFN, ctx=CTX, n_heads=N_HEADS, loops=LOOPS, engram_size=ENGRAM_SIZE
    )
    n_params = sum(p.numel() for p in model.parameters())
    print(f"TradeLM v6 Params: {n_params:,} | Supervised Samples: {N:,} (max_L={max_L})", flush=True)

    with torch.no_grad():
        z0 = model.forward_all_loops(ctx_t[:256], len_t[:256], s2_t[:256], s3_t[:256], s4_t[:256], h3_t[:256], h4_t[:256])[-1]
        start_loss = float(F.cross_entropy(z0, y_t[:256]).item())
    print(f"Start loss: {start_loss:.4f}", flush=True)

    epochs = 12
    bs = 512
    opt = torch.optim.AdamW(model.parameters(), lr=6.0e-3, weight_decay=1e-2)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs, eta_min=2e-4)

    final_loss = start_loss
    for ep in range(1, epochs + 1):
        model.train()
        perm = torch.randperm(N)
        ep_loss, steps = 0.0, 0
        for i in range(0, N, bs):
            idx = perm[i : i + bs]
            ml = int(len_arr[idx.numpy()].max())
            opt.zero_grad()
            zs = model.forward_all_loops(
                ctx_t[idx, :ml], len_t[idx], s2_t[idx], s3_t[idx], s4_t[idx], h3_t[idx], h4_t[idx]
            )
            loss_ce = F.cross_entropy(zs[-1], y_t[idx])
            loss_aux = sum(F.cross_entropy(z, y_t[idx]) for z in zs[:-1]) / max(len(zs) - 1, 1)
            loss = loss_ce + 0.15 * loss_aux
            loss.backward()
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1.5)
            opt.step()
            ep_loss += float(loss_ce.item())
            steps += 1
        sched.step()
        final_loss = ep_loss / max(steps, 1)
        if ep in (1, 2, 4, 6, 8, 10, epochs):
            print(f"  Epoch {ep:>2}/{epochs}: ce_loss={final_loss:.4f} ({time.time()-t0:.1f}s)", flush=True)

    # Patch v5 globals temporarily for exact INT8 export & prediction at CTX=128, ENGRAM_SIZE=768
    v5.CTX = CTX
    v5.ENGRAM_SIZE = ENGRAM_SIZE

    raw_payload = model.export_quantized_rust_json(bpe, N, start_loss, final_loss, 0.0, 0.0, 0.0)
    raw_payload["version"] = 6
    v5.apply_int8_to_model(model, raw_payload)

    ctrl_ok = sum(
        1 for line in ctrl_va
        if v5.greedy_complete_bpe(model, bpe, line.split(" act ")[0] + " act", max_new=6)
        == line.split(" act ")[1].replace(" end", "").strip()
    )
    ctrl_acc = ctrl_ok / max(len(ctrl_va), 1)

    co_ex, co_dg = 0, 0
    for line in co_va:
        pr, tg = line.split(" a ", 1)
        tg = tg.replace(" end", "").strip()
        got = v5.greedy_complete_bpe(model, bpe, pr + " a", max_new=44)
        co_ex += int(got == tg)
        co_dg += int(got.split()[:3] == tg.split()[:3])

    fut_ex, fut_dg = 0, 0
    for line in fut_va:
        pr, tg = line.split(" a ", 1)
        tg = tg.replace(" end", "").strip()
        got = v5.greedy_complete_bpe(model, bpe, pr + " a", max_new=44)
        fut_ex += int(got == tg)
        fut_dg += int(got.split()[:3] == tg.split()[:3])

    v6_dg = 0
    for line in v6_va:
        pr, tg = line.split(" a ", 1)
        tg = tg.replace(" end", "").strip()
        got = v5.greedy_complete_bpe(model, bpe, pr + " a", max_new=36)
        v6_dg += int(got.split()[:3] == tg.split()[:3])

    co_diag_acc = co_dg / max(len(co_va), 1)
    fut_diag_acc = fut_dg / max(len(fut_va), 1)
    v6_diag_acc = v6_dg / max(len(v6_va), 1)
    domain_acc = (co_diag_acc + fut_diag_acc + v6_diag_acc) / 3.0
    unseen_ticker_acc = 0.5 * (co_ex / max(len(co_va), 1) + fut_ex / max(len(fut_va), 1))

    print(
        f"\n[INT8 TradeLM v6 Holdouts]\n"
        f"  Review Controller:       {ctrl_ok}/{len(ctrl_va)} ({ctrl_acc*100:.2f}%)\n"
        f"  Unseen-Ticker Company:   exact={co_ex}/{len(co_va)}, diag={co_dg}/{len(co_va)} ({co_diag_acc*100:.1f}%)\n"
        f"  Unseen-Ticker Futures:   exact={fut_ex}/{len(fut_va)}, diag={fut_dg}/{len(fut_va)} ({fut_diag_acc*100:.1f}%)\n"
        f"  Unseen Router/FRED/Tilt: diag={v6_dg}/{len(v6_va)} ({v6_diag_acc*100:.1f}%)",
        flush=True,
    )

    raw_payload["controller_accuracy"] = round(float(ctrl_acc), 4)
    raw_payload["domain_accuracy"] = round(float(domain_acc), 4)
    raw_payload["unseen_ticker_accuracy"] = round(float(unseen_ticker_acc), 4)
    OUT.write_text(json.dumps(raw_payload))
    WEB_OUT.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(OUT, WEB_OUT)
    print(f"Exported INT8 TradeLM v6 -> {OUT} & {WEB_OUT} ({OUT.stat().st_size / 1e6:.2f} MB!)", flush=True)

    parity_prompts = [
        "state sym xauusd stance leanbuy blocked no unseen calendar announcements headlines act",
        "ctx company pltr growth high margins expanding balance netcash valuation fair guidance raised earnings clear q analyze company a",
        "ctx route solusd action buy primary zero_shot_peer regime clean_trend abstain low q summarize routed trade decision and risk a",
        "q how does the fred macro regime model work a",
    ]
    cases = []
    model.eval()
    with torch.no_grad():
        for pr in parity_prompts:
            ids = bpe.encode(pr)[-CTX:]
            best_i, best_p = v5.predict_next_id(model, ids)
            cases.append({
                "prompt": pr,
                "token_ids": ids,
                "expected_id": best_i,
                "expected_piece": bpe.vocab[best_i],
                "expected_prob": round(best_p, 6),
            })
    PARITY_OUT.write_text(json.dumps({"version": 6, "cases": cases}, indent=2))
    print(f"Wrote v6 INT8 parity fixture -> {PARITY_OUT}", flush=True)
    for q in parity_prompts[1:]:
        print(f"  SAMPLE [{q[:52]}...] -> {v5.greedy_complete_bpe(model, bpe, q, 32)}", flush=True)


if __name__ == "__main__":
    main()
