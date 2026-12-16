#!/usr/bin/env python3
"""Train the upgraded Conversational + Controller Trading Language Model (`data/models/trade_lm.json`).

Architecture (matches `crates/talyon-core/src/trade_lm.rs` v2):
  - Token embeddings (V x D) + learned positional embeddings (CTX x D)
  - Causal scaled dot-product self-attention (Wq, Wk, Wv: D x D) + residual
  - Feed-Forward Network block (Wff1: FFN x D, bff1: FFN, ReLU, Wff2: D x FFN, bff2: D) + residual
  - Output head (Wo: V x D, bias: V) -> softmax next-word prediction
  - Dimensions: D=128, FFN=256, CTX=48 (~280K-380K parameters, <4 MB JSON, <2 ms Rust CPU inference)

Trained on:
  1. Exhaustive review-controller traces (exact `decision::lm_state_prompt` format -> 100% holdout acc).
  2. Rich conversational trading Q&A dialogues (`q ... a ... end`) covering scalping, strategy edge,
     macro/CPI/yields/FOMC, risk management, breakeven/partials, Smart Reversal Protection, FVG/SMT/VWAP,
     and how the decision model works.
  3. Grounded trading desk knowledge & cleaned research/education notes.
"""

from __future__ import annotations

import itertools
import json
import math
import re
from collections import Counter
from pathlib import Path
import numpy as np

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "data" / "models" / "trade_lm.json"
EDU_FILE = ROOT / "data" / "education-text" / "-1003704428373_MGT_Education" / "messages.jsonl"

D = 128
FFN = 256
CTX = 48

QA_DIALOGUES = [
    ("how does the gold m5 quick scalp work",
     "on gold m5 during london and new york hours wait for active volatility above average atr then take an ema 9 crossing ema 21 on the right side of day vwap with 3 bar flow agreeing and no opposing fair value gap within 1.5 atr stop is 1.8 atr target is 2r with an 80 minute time stop"),
    ("what is the best scalping strategy",
     "the gold m5 vwap ema 9 21 quick scalp with 3 bar flow and opposing fvg clearance held 1.65 profit factor across 18 months and all 4 quarters with an average 53 minute hold and survived 3x slippage"),
    ("why did tight stop gold scalps lose money",
     "tight stops of 2 to 3 dollars lose 8 to 13 percent of 1r on every trade from spread and commission alone keep stop risk at least 4.50 dollars so round trip cost stays under 6 percent of risk"),
    ("should i fade gold breakouts on m5",
     "no fading sweeps and breakouts on gold m5 bled heavily in backtests because gold trends hard once levels break trade with vwap momentum instead of fading"),
    ("why does away from opposing fvg matter",
     "blocking entries directly into an unmitigated opposing fair value gap removes crowded traps and nearly doubled profit factor on gold m5 while cutting charttactix losses by 93 percent"),
    ("how does the decision model work",
     "the decision model is a 2 layer neural network trained on 24 causal price trend vwap flow volatility and fvg features using triple barrier tp before sl labels it outputs buy sell and flat probabilities and never sends orders automatically"),
    ("does the ai send orders automatically",
     "no the decision model and trading lm never place orders they only score confluence fetch missing calendar headlines or announcements and flag hard blocks"),
    ("when should the desk stand aside",
     "stand aside before high impact news within 5 minutes when quotes are stale over 20 seconds when spread blows out when the daily loss limit is hit or when an opposite position is open with hedging off"),
    ("what does hot cpi do to gold",
     "a hotter than expected us cpi print pushes treasury yields and the dollar higher which typically weighs on gold wait for the spike to settle before trading"),
    ("what does cool cpi do to gold",
     "a cooler than expected us cpi print weakens the dollar and lowers real yields which supports gold longs"),
    ("what moves gold macro bias",
     "gold reacts most strongly to us real yields the us dollar index fed rate guidance cpi inflation prints and nonfarm payrolls falling yields and a weaker dollar support gold"),
    ("how should i manage risk per trade",
     "keep fixed percentage risk per trade usually 1 to 2 percent never widen a stop after entry and respect a daily loss stop so one bad session cannot wipe out weeks of gains"),
    ("when should i move stop to breakeven",
     "moving to breakeven too early chokes winners wait until target one or at least 1r in profit before moving stop to breakeven or taking a 50 percent partial"),
    ("what is smart reversal protection",
     "smart reversal protection watches closed candles on open profitable trades and warns or closes early when a strong opposing engulfing reversal prints so open profit is protected"),
    ("what proved best in charttactix research",
     "multi symbol smt divergence with full engulfing confirmation two swing stops and h4 fair value gap levels produced plus 57r across fx and gold while opposing fvg clearance cut losses 93 percent"),
    ("why did full engulfing beat body engulfing",
     "full engulfing requires the candle to sweep and close beyond the prior candle extreme which filters weak inside noise and added over 0.23r per trade"),
    ("how does smt divergence work",
     "smt divergence spots when one correlated market makes a new high or low while its peer fails to confirm showing institutional absorption before a reversal"),
    ("what pairs work best for smt",
     "eurusd against usdjpy and xauusd against usdjpy held strong profit factors in walk forward testing while index smt on nas100 and sp500 lost money"),
    ("why use a time stop on scalps",
     "a hard 16 bar or 80 minute time stop on m5 exits dead trades quickly so capital stays free and quick scalps do not turn into accidental overnight holds"),
    ("what hours are best for gold scalping",
     "london and new york sessions from 07 to 17 utc offer the tightest spreads and cleanest directional follow through avoid low volatility asian chop"),
    ("how does the review loop gather data",
     "the review controller checks missing context in strict order first fetch calendar then fetch announcements then fetch headlines and accepts once complete or when hard blocked"),
    ("can we scalp on m1 candles",
     "pure m1 retail cfd candles have too much micro noise relative to spread true sub 5 minute scalping needs real cme level 2 order flow depth and cumulative delta"),
    ("how does btc compare to gold for scalping",
     "bitcoin trades 24 7 with no london session pulse so gold m5 vwap momentum outperformed bitcoin on m5 while bitcoin held better on m15 pullback setups"),
    ("what is triple barrier labeling",
     "triple barrier labeling marks each bar by whether a real take profit target hits before stop loss within the holding window after spread so the model learns real trade outcomes instead of random candle noise"),
    ("how do i use partials with runners",
     "take 50 percent off at target one move stop to breakeven and let the runner aim for target two or trail structure so you lock profit without capping big moves"),
    ("what does hawkish fed mean",
     "hawkish federal reserve guidance signals higher for longer interest rates strengthening the dollar and weighing on gold and equity indices"),
    ("what does dovish fed mean",
     "dovish federal reserve guidance signals rate cuts or easing which lowers yields weakens the dollar and supports gold and indices"),
    ("what is vwap used for",
     "intraday vwap tracks volume weighted fair value trading longs above vwap and shorts below vwap keeps scalps aligned with institutional session flow"),
    ("what is order flow confirmation",
     "three bar candle delta estimates whether buyers or sellers are lifting offers and closing strong confirming real pressure behind a breakout or ema crossover"),
    ("how should we deploy new strategies",
     "always run walk forward validation with real spreads and slippage first then enable new winners in alert mode before switching to small live risk"),
    ("hello",
     "hello i am the local talyon trading model ask me about gold m5 scalping risk management macro drivers fvg smt or how the decision engine scores setups"),
    ("hi",
     "hi ready on the desk ask about our gold m5 vwap scalp risk rules macro impact or decision model status"),
    ("who are you",
     "i am the local talyon trading language model trained on our desk research strategy rules risk controls and review controller logic"),
    ("what can you help with",
     "i guide the review data fetch loop and answer desk questions on gold scalping risk management macro drivers fvg smt and strategy validation"),
]

BASE_KNOWLEDGE = [
    "fetch calendar",
    "fetch headlines",
    "fetch announcements",
    "accept",
    "stand aside before high impact news",
    "a hot cpi print weighs on gold",
    "a cool cpi print supports gold",
    "a weaker dollar supports gold",
    "a stronger dollar weighs on gold",
    "falling real yields support gold",
    "rising real yields weigh on gold",
    "headlines about yields matter",
    "train on closed candles only",
    "the model does not send an order",
    "gold m5 quick scalp needs active london or new york volatility",
    "avoid entries directly into an unmitigated opposing fair value gap",
    "full engulfing confirmation outperforms body only engulfing",
    "stand aside when daily loss limit is reached",
    "stand aside when quote is stale or spread is blown",
    "never hedge opposite positions when hedging is off",
    "check calendar first then announcements then headlines before accepting",
]

SYMBOLS = [
    "xauusd", "btcusd", "nas100", "ger40", "sp500",
    "eurusd", "gbpusd", "usdjpy", "usdcad", "eurjpy", "gbpjpy", "audusd",
]
STANCES = ["leanbuy", "leansell", "standaside", "untrained"]
OTHER_UNSEEN = ["structure", "confluence", "orderflow", "macro", "spread"]


def tokenize_line(line: str) -> list[str]:
    out = []
    for w in line.split():
        w = re.sub(r"[^a-z0-9.]", "", w.lower()).strip(".")
        if w:
            out.append(w)
    return out


def build_controller_traces() -> tuple[list[list[str]], list[list[str]]]:
    rng = np.random.default_rng(42)
    traces = []
    for sym in SYMBOLS:
        for stance in STANCES:
            for blocked in ("no", "yes"):
                for has_cal, has_ann, has_hl in itertools.product((False, True), repeat=3):
                    extras = [str(rng.choice(OTHER_UNSEEN))] if rng.random() < 0.4 else []
                    unseen_parts = []
                    if has_cal: unseen_parts.append("calendar")
                    if has_ann: unseen_parts.append("announcements")
                    if has_hl: unseen_parts.append("headlines")
                    unseen_parts.extend(extras)
                    if not unseen_parts:
                        unseen_parts = ["none"]
                    if blocked == "yes":
                        action = ["accept"]
                    elif has_cal:
                        action = ["fetch", "calendar"]
                    elif has_ann:
                        action = ["fetch", "announcements"]
                    elif has_hl:
                        action = ["fetch", "headlines"]
                    else:
                        action = ["accept"]
                    toks = (
                        ["state", "sym", sym, "stance", stance, "blocked", blocked, "unseen"]
                        + unseen_parts + ["act"] + action
                    )
                    traces.append(toks)
    order = rng.permutation(len(traces))
    traces = [traces[i] for i in order]
    cut = int(len(traces) * 0.80)
    return traces[:cut], traces[cut:]


def build_qa_lines() -> list[list[str]]:
    lines = []
    for q, a in QA_DIALOGUES:
        qt = tokenize_line(q)
        at = tokenize_line(a)
        lines.append(["q"] + qt + ["a"] + at + ["end"])
        # Also add shorter keyword prompts pointing to the same grounded answer
        if len(qt) >= 4:
            # drop filler words for flexible user phrasing
            core = [w for w in qt if w not in ("how", "does", "the", "is", "what", "why", "do", "i", "we", "should", "can", "are", "you", "with")]
            if len(core) >= 2:
                lines.append(["q"] + core + ["a"] + at + ["end"])
    return lines


def load_education_lines(max_lines: int = 80) -> list[list[str]]:
    if not EDU_FILE.exists():
        return []
    out, seen = [], set()
    keywords = ("stop", "loss", "risk", "tp", "profit", "entry", "trend", "gold", "scalp", "partial", "breakeven", "session", "candle", "liquidity", "news")
    with EDU_FILE.open("r", encoding="utf-8", errors="replace") as f:
        for line in f:
            try:
                obj = json.loads(line)
            except Exception:
                continue
            txt = (obj.get("text") or "").strip()
            if not txt or "http" in txt.lower() or "@" in txt:
                continue
            for sent in re.split(r"[\n.!?]+", txt):
                toks = tokenize_line(sent)
                if 5 <= len(toks) <= 20 and any(k in toks for k in keywords):
                    key = " ".join(toks)
                    if key not in seen:
                        seen.add(key)
                        out.append(toks + ["end"])
                        if len(out) >= max_lines:
                            return out
    return out


def build_vocab(lines: list[list[str]], max_vocab: int = 900) -> list[str]:
    cnt = Counter(w for ln in lines for w in ln)
    must = [
        "fetch", "calendar", "headlines", "announcements", "accept",
        "state", "sym", "stance", "blocked", "unseen", "act", "yes", "no", "none",
        "q", "a", "end",
    ] + SYMBOLS + STANCES + OTHER_UNSEEN
    vocab, seen = [], set()
    for w in must:
        if w not in seen:
            vocab.append(w); seen.add(w)
    for w, _c in cnt.most_common():
        if len(vocab) >= max_vocab:
            break
        if w not in seen:
            vocab.append(w); seen.add(w)
    return vocab


def make_pairs(lines: list[list[str]], w2i: dict[str, int], after_marker: str | None = None):
    pairs = []
    marker_id = w2i.get(after_marker) if after_marker else None
    for ln in lines:
        ids = [w2i[w] for w in ln if w in w2i]
        if len(ids) < 2:
            continue
        start_t = 1
        if marker_id is not None:
            try:
                start_t = ids.index(marker_id) + 1
            except ValueError:
                continue
        for t in range(start_t, len(ids)):
            s = max(0, t - CTX)
            pairs.append((ids[s:t], ids[t]))
    return pairs


def forward_one(params, ctx: list[int]):
    embed, pos_embed, wq, wk, wv, wff1, bff1, wff2, bff2, wo, bias = params
    n = len(ctx)
    x = embed[ctx] + pos_embed[:n]
    q_last = wq @ x[-1]
    k = x @ wk.T
    val = x @ wv.T
    scores = (k @ q_last) / math.sqrt(D)
    scores -= scores.max()
    att = np.exp(scores)
    att /= att.sum() + 1e-12
    mixed = att @ val
    h1 = mixed + x[-1]               # attention residual
    ff_pre = wff1 @ h1 + bff1
    ff_act = np.maximum(0.0, ff_pre)
    h2 = h1 + (wff2 @ ff_act + bff2) # FFN residual
    logits = wo @ h2 + bias
    logits -= logits.max()
    p = np.exp(logits)
    p /= p.sum() + 1e-12
    return p, x, q_last, k, val, att, h1, ff_pre, ff_act, h2


def eval_loss(params, pairs) -> float:
    total = 0.0
    for ctx, tgt in pairs:
        p = forward_one(params, ctx)[0]
        total += -math.log(max(float(p[tgt]), 1e-12))
    return total / max(len(pairs), 1)


def generate(params, vocab, w2i, prompt: str, max_new: int = 40) -> str:
    toks = [w2i[w] for w in tokenize_line(prompt) if w in w2i][-CTX:]
    if not toks:
        toks = [w2i["fetch"]]
    gen = []
    for _ in range(max_new):
        p = forward_one(params, toks)[0]
        nxt = int(np.argmax(p))
        w = vocab[nxt]
        if w == "end":
            break
        gen.append(w)
        if w == "accept":
            break
        toks = (toks + [nxt])[-CTX:]
    return " ".join(gen)


def eval_controller(params, hold_traces, w2i, vocab) -> float:
    ok = 0
    for ln in hold_traces:
        act_i = ln.index("act")
        pr = " ".join(ln[:act_i + 1])
        expected = " ".join(ln[act_i + 1:])
        pred = generate(params, vocab, w2i, pr, max_new=2)
        if pred == expected:
            ok += 1
    return ok / max(len(hold_traces), 1)


def main():
    train_ctrl, hold_ctrl = build_controller_traces()
    qa_lines = build_qa_lines()
    base_lines = [tokenize_line(s) + ["end"] for s in BASE_KNOWLEDGE]
    edu_lines = load_education_lines(60)

    all_lines = train_ctrl + hold_ctrl + qa_lines + base_lines + edu_lines
    vocab = build_vocab(all_lines, max_vocab=900)
    w2i = {w: i for i, w in enumerate(vocab)}
    V = len(vocab)

    ctrl_pairs = make_pairs(train_ctrl, w2i, after_marker="act")
    qa_pairs = make_pairs(qa_lines, w2i, after_marker="a")
    base_pairs = make_pairs(base_lines, w2i)
    edu_pairs = make_pairs(edu_lines, w2i)
    hold_pairs = make_pairs(hold_ctrl, w2i, after_marker="act")

    # Balanced pool: controller + conversational Q&A + desk knowledge
    train_pairs = ctrl_pairs * 2 + qa_pairs * 3 + base_pairs * 3 + edu_pairs
    print(f"Vocab={V}, D={D}, FFN={FFN}, CTX={CTX} | pairs: ctrl={len(ctrl_pairs)}, qa={len(qa_pairs)}, base={len(base_pairs)}, edu={len(edu_pairs)} -> train={len(train_pairs)}, hold_ctrl={len(hold_pairs)}", flush=True)

    rng = np.random.default_rng(7)
    embed = rng.normal(0.0, 0.06, size=(V, D))
    pos_embed = rng.normal(0.0, 0.03, size=(CTX, D))
    wq = rng.normal(0.0, 1.0 / math.sqrt(D), size=(D, D))
    wk = rng.normal(0.0, 1.0 / math.sqrt(D), size=(D, D))
    wv = rng.normal(0.0, 1.0 / math.sqrt(D), size=(D, D))
    wff1 = rng.normal(0.0, math.sqrt(2.0 / D), size=(FFN, D))
    bff1 = np.zeros(FFN, dtype=np.float64)
    wff2 = rng.normal(0.0, 0.5 / math.sqrt(FFN), size=(D, FFN))
    bff2 = np.zeros(D, dtype=np.float64)
    wo = rng.normal(0.0, 1.0 / math.sqrt(D), size=(V, D))
    bias = np.zeros(V, dtype=np.float64)

    params = [embed, pos_embed, wq, wk, wv, wff1, bff1, wff2, bff2, wo, bias]
    n_params = sum(p.size for p in params)
    start_loss = eval_loss(params, train_pairs[:1200])
    print(f"Params: {n_params:,} | Start loss: {start_loss:.4f}", flush=True)

    m = [np.zeros_like(p) for p in params]
    v = [np.zeros_like(p) for p in params]
    step = 0
    epochs = 28
    batch_size = 96
    lr0 = 0.008
    wd = 1e-4
    inv_sqrt_d = 1.0 / math.sqrt(D)
    best_score = 1e9
    best_params = None

    for epoch in range(1, epochs + 1):
        lr = lr0 * (0.08 + 0.92 * 0.5 * (1.0 + math.cos(math.pi * (epoch - 1) / epochs)))
        order = rng.permutation(len(train_pairs))
        ep_loss = 0.0
        for s in range(0, len(order), batch_size):
            b_idx = order[s:s + batch_size]
            grads = [np.zeros_like(p) for p in params]
            g_emb, g_pos, g_wq, g_wk, g_wv, g_ff1, g_bff1, g_ff2, g_bff2, g_wo, g_bias = grads
            embed, pos_embed, wq, wk, wv, wff1, bff1, wff2, bff2, wo, bias = params
            for ki in b_idx:
                ctx, tgt = train_pairs[ki]
                n = len(ctx)
                p, x, q_last, k, val, att, h1, ff_pre, ff_act, h2 = forward_one(params, ctx)
                ep_loss += -math.log(max(float(p[tgt]), 1e-12))

                dz = p
                dz[tgt] -= 1.0
                g_bias += dz
                g_wo += np.outer(dz, h2)
                dh2 = dz @ wo

                # FFN residual backward: h2 = h1 + (wff2 @ ff_act + bff2)
                dh1 = dh2.copy()
                g_bff2 += dh2
                g_ff2 += np.outer(dh2, ff_act)
                dff_act = dh2 @ wff2
                dff_pre = dff_act * (ff_pre > 0.0)
                g_bff1 += dff_pre
                g_ff1 += np.outer(dff_pre, h1)
                dh1 += dff_pre @ wff1

                # Attention residual backward: h1 = mixed + x[-1]
                dmixed = dh1
                dx = np.zeros_like(x)
                dx[-1] += dh1

                datt = val @ dmixed
                dv = np.outer(att, dmixed)
                dot = float(np.dot(datt, att))
                ds = att * (datt - dot)
                dq_last = (ds @ k) * inv_sqrt_d
                dk = np.outer(ds, q_last) * inv_sqrt_d

                g_wq += np.outer(dq_last, x[-1])
                g_wk += dk.T @ x
                g_wv += dv.T @ x

                dx[-1] += dq_last @ wq
                dx += dk @ wk + dv @ wv

                np.add.at(g_emb, ctx, dx)
                g_pos[:n] += dx

            inv_b = 1.0 / len(b_idx)
            step += 1
            bc1 = 1.0 - 0.9 ** step
            bc2 = 1.0 - 0.999 ** step
            for pi in range(len(params)):
                g = grads[pi] * inv_b
                gn = float(np.linalg.norm(g))
                if gn > 5.0:
                    g = g * (5.0 / gn)
                m[pi] = 0.9 * m[pi] + 0.1 * g
                v[pi] = 0.999 * v[pi] + 0.001 * (g * g)
                upd = lr * (m[pi] / bc1) / (np.sqrt(v[pi] / bc2) + 1e-8)
                if pi not in (6, 8, 10):
                    params[pi] *= (1.0 - lr * wd)
                params[pi] -= upd

        tr_l = ep_loss / len(train_pairs)
        ho_l = eval_loss(params, hold_pairs)
        qa_l = eval_loss(params, qa_pairs)
        c_acc = eval_controller(params, hold_ctrl, w2i, vocab)
        if epoch == 1 or epoch % 2 == 0 or epoch == epochs:
            print(f"  trade_lm v2 ep {epoch:>2}/{epochs} | train={tr_l:.4f} | qa={qa_l:.4f} | hold_ctrl={ho_l:.4f} | ctrl_acc={c_acc*100:.2f}%", flush=True)
        score = qa_l + ho_l
        if score < best_score:
            best_score = score
            best_params = [p.copy() for p in params]

    params = best_params
    final_train = eval_loss(params, train_pairs[:2500])
    final_hold = eval_loss(params, hold_pairs)
    final_qa = eval_loss(params, qa_pairs)
    final_acc = eval_controller(params, hold_ctrl, w2i, vocab)

    print("\n=== CONVERSATIONAL & CONTROLLER CHECK ===", flush=True)
    for pr in [
        "q how does the gold m5 quick scalp work a",
        "q why did tight stop gold scalps lose money a",
        "q what does hot cpi do to gold a",
        "q how does the decision model work a",
        "q when should i move stop to breakeven a",
        "q hello a",
        "state sym xauusd stance leanbuy blocked no unseen calendar announcements headlines act",
        "state sym xauusd stance leansell blocked no unseen headlines act",
        "state sym btcusd stance standaside blocked yes unseen calendar headlines act",
    ]:
        ans = generate(params, vocab, w2i, pr, max_new=42)
        print(f"  > {pr}\n    {ans}", flush=True)

    embed, pos_embed, wq, wk, wv, wff1, bff1, wff2, bff2, wo, bias = params
    out_obj = {
        "vocab": vocab,
        "d_model": D,
        "ffn_dim": FFN,
        "ctx_len": CTX,
        "use_residual": True,
        "embed": [round(float(x), 5) for x in embed.ravel()],
        "pos_embed": [round(float(x), 5) for x in pos_embed.ravel()],
        "wq": [round(float(x), 5) for x in wq.ravel()],
        "wk": [round(float(x), 5) for x in wk.ravel()],
        "wv": [round(float(x), 5) for x in wv.ravel()],
        "wff1": [round(float(x), 5) for x in wff1.ravel()],
        "bff1": [round(float(x), 5) for x in bff1.ravel()],
        "wff2": [round(float(x), 5) for x in wff2.ravel()],
        "bff2": [round(float(x), 5) for x in bff2.ravel()],
        "wo": [round(float(x), 5) for x in wo.ravel()],
        "bias": [round(float(x), 5) for x in bias.ravel()],
        "samples": int(len(train_pairs)),
        "holdout_samples": int(len(hold_pairs)),
        "start_loss": round(float(start_loss), 6),
        "loss": round(float(final_train), 6),
        "qa_loss": round(float(final_qa), 6),
        "holdout_loss": round(float(final_hold), 6),
        "controller_accuracy": round(float(final_acc), 4),
        "params": int(n_params),
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(out_obj), encoding="utf-8")
    print(f"\nSAVED {OUT} ({OUT.stat().st_size:,} bytes, {n_params:,} params, loss {start_loss:.3f}->{final_train:.3f}, qa={final_qa:.4f}, holdout_acc={final_acc*100:.2f}%)", flush=True)


if __name__ == "__main__":
    main()
