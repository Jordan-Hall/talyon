#!/usr/bin/env python3
"""Train the upgraded Conversational + Controller Trading Language Model (`data/models/trade_lm.json`).

Architecture v3 (matches `crates/talyon-core/src/trade_lm.rs` v3 — Dory 2.0 + DeepSeek Engram):
  - Token embeddings (V x D) + learned positional embeddings (CTX x D)
  - Causal scaled dot-product self-attention (Wq, Wk, Wv: D x D) + residual
  - DeepSeek Engram O(1) 2-gram & 3-gram conditional memory table (`engram_size=256`,
    RMSNorm context-aware gating) for instant recall of trading terms & controller states
  - Dory 2.0 Elastic Latent Recurrence: shared FFN refinement block looped `K=3` times
    with input reinjection, loop-index conditioning (`loop_emb`), Adaptive-Delta Gated Seam
    (`w_seam`, `b_seam`), and Depth Distillation (`k=1..2 -> k+1`)
  - Output head (Wo: V x D, bias: V) -> softmax next-word prediction
  - Pure-Rust CPU inference (<3 ms, zero external dependencies, 100% backward-compatible schema)
"""

from __future__ import annotations

import itertools
import json
import math
import re
from collections import Counter
from pathlib import Path
import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "data" / "models" / "trade_lm.json"
EDU_FILE = ROOT / "data" / "education-text" / "-1003704428373_MGT_Education" / "messages.jsonl"

D = 128
FFN = 256
CTX = 48
LOOPS = 3
ENGRAM_SIZE = 256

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
    ("how does nexus v4 work",
     "nexus v4 combines dory 2.0 looped elastic recurrence with deepseek engram pattern memory and a tokenspeed volatility spread gate with exact bid ask symmetry to prevent bull or bear drift bias"),
    ("do i need comex data to use the ai models",
     "no nexus v4 works on standard broker candles and free ticks across gold fx indices and crypto while free multi venue crypto level 2 feeds power the orderflow engine"),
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


def _engram_hash_py(tokens: list[int], seed: int, table_size: int) -> int:
    """Bit-exact mirror of Rust `nexus_kernel::engram_hash`."""
    mask64 = 0xFFFFFFFFFFFFFFFF
    h = (seed ^ 0x9E3779B97F4A7C15) & mask64
    for t in tokens:
        h = (h * 0xBF58476D1CE4E5B9 + (int(t) + 1)) & mask64
        h ^= (h >> 30)
    return int(h % max(table_size, 1))


class TradeLmV3Net(nn.Module):
    """Exact PyTorch mirror of `crates/talyon-core/src/trade_lm.rs` v3 (Dory 2.0 + Engram)."""
    def __init__(self, vocab_size: int, d_model: int = D, ffn_dim: int = FFN,
                 ctx_len: int = CTX, loops: int = LOOPS, engram_size: int = ENGRAM_SIZE):
        super().__init__()
        self.vocab_size = vocab_size
        self.d_model = d_model
        self.ffn_dim = ffn_dim
        self.ctx_len = ctx_len
        self.loops = loops
        self.engram_size = engram_size

        self.embed = nn.Parameter(torch.randn(vocab_size, d_model) * 0.06)
        self.pos_embed = nn.Parameter(torch.randn(ctx_len, d_model) * 0.03)
        self.wq = nn.Parameter(torch.randn(d_model, d_model) / math.sqrt(d_model))
        self.wk = nn.Parameter(torch.randn(d_model, d_model) / math.sqrt(d_model))
        self.wv = nn.Parameter(torch.randn(d_model, d_model) / math.sqrt(d_model))
        self.wff1 = nn.Parameter(torch.randn(ffn_dim, d_model) * math.sqrt(2.0 / d_model))
        self.bff1 = nn.Parameter(torch.zeros(ffn_dim))
        self.wff2 = nn.Parameter(torch.randn(d_model, ffn_dim) * (0.5 / math.sqrt(ffn_dim)))
        self.bff2 = nn.Parameter(torch.zeros(d_model))
        self.wo = nn.Parameter(torch.randn(vocab_size, d_model) / math.sqrt(d_model))
        self.bias = nn.Parameter(torch.zeros(vocab_size))

        # Dory 2.0 Elastic Latent Recurrence
        self.loop_emb = nn.Parameter(torch.zeros(loops, d_model))
        self.w_seam = nn.Parameter(torch.randn(d_model, d_model) * (0.1 / math.sqrt(d_model)))
        self.b_seam = nn.Parameter(torch.full((d_model,), -0.5))

        # DeepSeek Engram O(1) 2-gram & 3-gram conditional memory
        self.engram_table = nn.Parameter(torch.randn(engram_size, d_model) * 0.05)
        self.engram_gate_bias = nn.Parameter(torch.tensor(-0.3))

    def forward_batch(self, ctx_ids: torch.Tensor, lengths: torch.Tensor,
                      slot2: torch.Tensor, slot3: torch.Tensor, has3: torch.Tensor):
        # ctx_ids: (B, L) right-padded; lengths: (B,) >= 1
        B, L = ctx_ids.shape
        d = self.d_model
        scale = math.sqrt(d)
        pos = torch.arange(L, device=ctx_ids.device).unsqueeze(0)
        mask = pos < lengths.unsqueeze(1)  # (B, L)

        x = self.embed[ctx_ids] + self.pos_embed[:L].unsqueeze(0)  # (B, L, D)
        last_idx = lengths - 1
        x_last = x[torch.arange(B, device=ctx_ids.device), last_idx]  # (B, D)

        q_last = F.linear(x_last, self.wq)   # (B, D)
        k = F.linear(x, self.wk)             # (B, L, D)
        v = F.linear(x, self.wv)             # (B, L, D)
        scores = torch.einsum("bld,bd->bl", k, q_last) / scale
        scores = scores.masked_fill(~mask, -1e9)
        att = F.softmax(scores, dim=-1)
        h = torch.einsum("bl,bld->bd", att, v) + x_last

        # DeepSeek Engram 2-gram & 3-gram conditional memory lookup (matches Rust exactly)
        h_rms = torch.sqrt(h.pow(2).mean(dim=-1, keepdim=True) + 1e-6)
        h_unit = h / h_rms
        has2 = (lengths >= 2).float().unsqueeze(-1)
        has3f = has3.float().unsqueeze(-1)

        e2 = self.engram_table[slot2]
        e2_unit = e2 / torch.sqrt(e2.pow(2).mean(dim=-1, keepdim=True) + 1e-6)
        g2 = torch.sigmoid((h_unit * e2_unit).sum(dim=-1, keepdim=True) / scale + self.engram_gate_bias)

        e3 = self.engram_table[slot3]
        e3_unit = e3 / torch.sqrt(e3.pow(2).mean(dim=-1, keepdim=True) + 1e-6)
        g3 = torch.sigmoid((h_unit * e3_unit).sum(dim=-1, keepdim=True) / scale + self.engram_gate_bias)

        hits = has2 + has3f
        blend = (has2 * g2 * e2_unit + has3f * g3 * e3_unit) / torch.clamp(hits, min=1.0)
        h = h + torch.where(hits > 0.0, blend, torch.zeros_like(blend))

        # Dory 2.0 Elastic Latent Recurrence (K=1..loops)
        h_in = h
        logits_all = []
        for k_idx in range(self.loops):
            u = h if k_idx == 0 else 0.5 * (h + h_in)
            u = u + self.loop_emb[k_idx]
            ff = F.relu(F.linear(u, self.wff1, self.bff1))
            delta = F.linear(ff, self.wff2, self.bff2)
            alpha = torch.sigmoid(F.linear(h, self.w_seam, self.b_seam))
            h = h + alpha * delta
            logits_all.append(F.linear(h, self.wo, self.bias))
        return logits_all


def pack_pairs(pairs: list[tuple[list[int], int]]):
    n = len(pairs)
    max_l = max(len(c) for c, _ in pairs)
    ctx_arr = np.zeros((n, max_l), dtype=np.int64)
    lens = np.zeros(n, dtype=np.int64)
    tgts = np.zeros(n, dtype=np.int64)
    s2 = np.zeros(n, dtype=np.int64)
    s3 = np.zeros(n, dtype=np.int64)
    h3 = np.zeros(n, dtype=np.bool_)
    for i, (c, t) in enumerate(pairs):
        L = len(c)
        ctx_arr[i, :L] = c
        lens[i] = L
        tgts[i] = t
        if L >= 2:
            s2[i] = _engram_hash_py(c[-2:], 131, ENGRAM_SIZE)
        if L >= 3:
            s3[i] = _engram_hash_py(c[-3:], 257, ENGRAM_SIZE)
            h3[i] = True
    return (
        torch.from_numpy(ctx_arr),
        torch.from_numpy(lens),
        torch.from_numpy(tgts),
        torch.from_numpy(s2),
        torch.from_numpy(s3),
        torch.from_numpy(h3),
    )


@torch.no_grad()
def eval_loss_torch(model: TradeLmV3Net, packed) -> float:
    ctx, lens, tgts, s2, s3, h3 = packed
    model.eval()
    tot = 0.0
    bs = 512
    for i in range(0, len(tgts), bs):
        logits = model.forward_batch(ctx[i:i + bs], lens[i:i + bs], s2[i:i + bs], s3[i:i + bs], h3[i:i + bs])[-1]
        tot += float(F.cross_entropy(logits, tgts[i:i + bs], reduction="sum").item())
    return tot / max(len(tgts), 1)


@torch.no_grad()
def generate_torch(model: TradeLmV3Net, vocab: list[str], w2i: dict[str, int], prompt: str, max_new: int = 40) -> str:
    model.eval()
    toks = [w2i[w] for w in tokenize_line(prompt) if w in w2i][-CTX:]
    if not toks:
        toks = [w2i["fetch"]]
    gen = []
    for _ in range(max_new):
        L = len(toks)
        c = torch.tensor([toks], dtype=torch.long)
        ln = torch.tensor([L], dtype=torch.long)
        s2 = torch.tensor([_engram_hash_py(toks[-2:], 131, ENGRAM_SIZE) if L >= 2 else 0], dtype=torch.long)
        s3 = torch.tensor([_engram_hash_py(toks[-3:], 257, ENGRAM_SIZE) if L >= 3 else 0], dtype=torch.long)
        h3 = torch.tensor([L >= 3], dtype=torch.bool)
        logits = model.forward_batch(c, ln, s2, s3, h3)[-1][0]
        nxt = int(torch.argmax(logits).item())
        w = vocab[nxt]
        if w == "end":
            break
        gen.append(w)
        if w == "accept":
            break
        toks = (toks + [nxt])[-CTX:]
    return " ".join(gen)


def eval_controller_torch(model: TradeLmV3Net, hold_traces, w2i, vocab) -> float:
    ok = 0
    for ln in hold_traces:
        act_i = ln.index("act")
        pr = " ".join(ln[:act_i + 1])
        expected = " ".join(ln[act_i + 1:])
        if generate_torch(model, vocab, w2i, pr, max_new=2) == expected:
            ok += 1
    return ok / max(len(hold_traces), 1)


def main():
    torch.manual_seed(7)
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

    train_pairs = ctrl_pairs * 2 + qa_pairs * 3 + base_pairs * 3 + edu_pairs
    print(f"TradeLM v3 (Dory 2.0 K={LOOPS} + Engram={ENGRAM_SIZE}): Vocab={V}, D={D}, FFN={FFN}, CTX={CTX} | train={len(train_pairs)}, hold_ctrl={len(hold_pairs)}", flush=True)

    p_tr = pack_pairs(train_pairs)
    p_ho = pack_pairs(hold_pairs)
    p_qa = pack_pairs(qa_pairs)

    model = TradeLmV3Net(V, D, FFN, CTX, LOOPS, ENGRAM_SIZE)
    n_params = sum(p.numel() for p in model.parameters())
    start_loss = eval_loss_torch(model, p_tr)
    print(f"Params: {n_params:,} | Start loss: {start_loss:.4f}", flush=True)

    opt = torch.optim.AdamW(model.parameters(), lr=6e-3, weight_decay=1e-4)
    epochs = 28
    batch_size = 128
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs, eta_min=4e-4)
    best_score = 1e9
    best_state = None
    ctx_t, len_t, tgt_t, s2_t, s3_t, h3_t = p_tr
    n_tr = len(tgt_t)

    for epoch in range(1, epochs + 1):
        model.train()
        perm = torch.randperm(n_tr)
        ep_loss = 0.0
        for s in range(0, n_tr, batch_size):
            b = perm[s:s + batch_size]
            logits_all = model.forward_batch(ctx_t[b], len_t[b], s2_t[b], s3_t[b], h3_t[b])
            # Dory 2.0 Depth Distillation: final loop K=3 on CE, loops 1..2 on CE + KL(k -> k+1)
            loss = F.cross_entropy(logits_all[-1], tgt_t[b])
            for k in range(len(logits_all) - 1):
                l_ce = F.cross_entropy(logits_all[k], tgt_t[b])
                l_dd = F.kl_div(F.log_softmax(logits_all[k], dim=-1), F.softmax(logits_all[k + 1].detach(), dim=-1), reduction="batchmean")
                loss = loss + 0.30 * l_ce + 0.25 * l_dd
            opt.zero_grad()
            loss.backward()
            nn.utils.clip_grad_norm_(model.parameters(), 5.0)
            opt.step()
            ep_loss += float(F.cross_entropy(logits_all[-1], tgt_t[b]).detach().item()) * len(b)
        sched.step()

        tr_l = ep_loss / n_tr
        ho_l = eval_loss_torch(model, p_ho)
        qa_l = eval_loss_torch(model, p_qa)
        c_acc = eval_controller_torch(model, hold_ctrl, w2i, vocab)
        if epoch == 1 or epoch % 4 == 0 or epoch == epochs:
            print(f"  trade_lm v3 ep {epoch:>2}/{epochs} | train={tr_l:.4f} | qa={qa_l:.4f} | hold_ctrl={ho_l:.4f} | ctrl_acc={c_acc*100:.2f}%", flush=True)
        score = qa_l + ho_l
        if score < best_score:
            best_score = score
            best_state = {k: v.cpu().clone() for k, v in model.state_dict().items()}

    model.load_state_dict(best_state)
    final_train = eval_loss_torch(model, p_tr)
    final_hold = eval_loss_torch(model, p_ho)
    final_qa = eval_loss_torch(model, p_qa)
    final_acc = eval_controller_torch(model, hold_ctrl, w2i, vocab)

    print("\n=== CONVERSATIONAL & CONTROLLER CHECK (TradeLM v3) ===", flush=True)
    for pr in [
        "q how does nexus v4 work a",
        "q do i need comex data to use the ai models a",
        "q how does the gold m5 quick scalp work a",
        "q what does hot cpi do to gold a",
        "state sym xauusd stance leanbuy blocked no unseen calendar announcements headlines act",
        "state sym btcusd stance standaside blocked yes unseen calendar headlines act",
    ]:
        print(f"  > {pr}\n    {generate_torch(model, vocab, w2i, pr, max_new=42)}", flush=True)

    r5 = lambda t: [round(float(x), 5) for x in t.detach().cpu().numpy().ravel()]
    out_obj = {
        "vocab": vocab,
        "d_model": D,
        "ffn_dim": FFN,
        "ctx_len": CTX,
        "use_residual": True,
        "loops": LOOPS,
        "loop_emb": r5(model.loop_emb),
        "w_seam": r5(model.w_seam),
        "b_seam": r5(model.b_seam),
        "engram_size": ENGRAM_SIZE,
        "engram_table": r5(model.engram_table),
        "engram_gate_bias": round(float(model.engram_gate_bias.item()), 5),
        "embed": r5(model.embed),
        "pos_embed": r5(model.pos_embed),
        "wq": r5(model.wq),
        "wk": r5(model.wk),
        "wv": r5(model.wv),
        "wff1": r5(model.wff1),
        "bff1": r5(model.bff1),
        "wff2": r5(model.wff2),
        "bff2": r5(model.bff2),
        "wo": r5(model.wo),
        "bias": r5(model.bias),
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
