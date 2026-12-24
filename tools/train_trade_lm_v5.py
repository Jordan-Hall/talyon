#!/usr/bin/env python3
"""Train Talyon TradeLM v5 — Subword BPE + Per-Row INT8 Quantized Dory 2.0 + DeepSeek Engram LLM.

Major upgrades over TradeLM v4:
  1. **True Subword BPE Tokenizer** (pure-Rust compatible, ~1,100 subwords + ASCII char fallback):
     Zero `<unk>` drops! Handles ANY unseen company ticker (PLTR, SMCI, ARM, AVGO, MSTR, COIN),
     futures contract (MES, MNQ, MGC, MCL, ZN), or numeric price/ratio cleanly!
  2. **Per-Row Symmetric INT8 Quantization (`QuantMatrix` + Base64)**:
     Compresses a **larger** `D=192, FFN=384, CTX=112, 4-head Attn + Dory 2.0 GDP + 2/3/4-gram Engram + K=4 ELR`
     model (~1.0M params) down to **~1.4 MB on disk** (4x smaller than v4's 5.86 MB!) while enabling
     blazing-fast KV-cached `f32`/`i8` SIMD inference in pure Rust!
  3. **Expanded Financial & Quant Corpus**:
     - Review Controller Routing (100% unseen holdout)
     - Company Fundamental Analyst (including SEC 10-K/FCF/SBC/ROIC + **strictly unseen tickers** holdout!)
     - Futures Term-Structure, Open Interest 4-Quadrant & Orderflow Analyst (including unseen micro futures!)
     - Deep Desk Q&A covering equities, futures, Nexus v6 (Lévy Area, FracDiff, ChebyKAN, ObliviousGBDT,
       Titans memory, PortfolioRiskAllocator, LiveDriftGuard, 50-stock cross-sectional ranker).
"""
from __future__ import annotations

import base64
import itertools
import json
import math
import re
import sys
import time
from collections import Counter
from pathlib import Path

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

torch.set_num_threads(4)

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import train_trade_lm_v4 as v4  # noqa: E402

OUT = ROOT / "data" / "models" / "trade_lm.json"
PARITY_OUT = ROOT / "data" / "models" / "_trade_lm_parity.json"

D = 192
FFN = 384
CTX = 112
N_HEADS = 4
LOOPS = 4
ENGRAM_SIZE = 512
GDP_HEADS = 4
GDP_D_HEAD = 4
GDP_NH = 2
TARGET_VOCAB = 1150

# ------------------------------------------------------------------ 1. Expanded V5 Q&A + Unseen-Ticker Corpus

EXTRA_V5_QA = [
    # SEC filings, advanced equity fundamentals & unseen-ticker general knowledge
    ("what is roic and why does it matter",
     "return on invested capital measures net operating profit after tax divided by total debt plus equity minus cash durable compounders sustain roic well above their cost of capital"),
    ("how does stock based compensation affect free cash flow",
     "heavy stock based compensation inflates reported operating cash flow because it is a non cash expense always subtract sbc or check diluted share count growth to measure true owner earnings"),
    ("what is a debt maturity wall",
     "a debt maturity wall occurs when a leveraged company must refinance large bond or loan maturities at much higher interest rates threatening margins free cash flow or forcing equity dilution"),
    ("what should i look for in a 10k or 10q filing",
     "read revenue disaggregation gross margin drivers deferred revenue backlog inventory turnover cash conversion debt schedule share dilution and management risk factor changes"),
    ("what is operating leverage in a company",
     "high operating leverage means fixed costs stay flat while revenue scales causing operating margins and earnings per share to expand much faster than sales during growth and compress sharply in downturns"),
    ("how do share buybacks create value",
     "buybacks create value when funded by genuine free cash flow at reasonable valuations and actually shrink diluted share count rather than merely offsetting executive stock compensation"),
    # Nexus v6, Rough-Path Lévy Area, FracDiff, ChebyKAN, ObliviousGBDT, Portfolio Allocator, 50-Stock Ranker
    ("how does nexus v6 improve over nexus v5",
     "nexus v6 adds cross asset peer conditioning rough path depth 2 levy area lead lag fractional differentiation orthogonal chebyshev kan layers branchless oblivious gbdt residual fusion titans online surprise memory and a zero alloc f32 simd kernel"),
    ("what is levy area lead lag",
     "depth 2 rough path levy area measures exact mathematical lead lag causality between two asset streams such as usdjpy leading eurjpy or volume leading price without fitting extra parameters"),
    ("what is fractional differentiation in trading",
     "fractional differentiation with d around 0.40 makes price series stationary for machine learning while preserving long range trend and structural memory that ordinary integer returns destroy"),
    ("what is chebykan in nexus v6",
     "chebykan projects inputs through orthogonal chebyshev polynomials t2 and t3 to capture sharp financial saturation dead zones and volatility u curves with exact bid ask sign equivariance"),
    ("what is oblivious gbdt fusion",
     "catboost style oblivious gradient boosted trees evaluate symmetric regime splits branchlessly in nanoseconds and fuse with neural logits to sharpen macro and volatility boundaries"),
    ("how does the correlation portfolio risk allocator work",
     "the portfolio risk allocator computes exact correlated heat across open positions using pairwise asset correlations and scales size inversely to nexus vol v2 volatility preventing stacked btc and eth risk"),
    ("what is the live drift circuit breaker",
     "live drift guard tracks rolling 50 trade profit factor and drawdown per model automatically halving size on yellow caution and demoting decaying models to wait until retrained"),
    ("how does the 50 stock cross sectional ranker work",
     "the cross sectional ranker scores 50 liquid us equities every 5 days on free daily price macro breadth fracdiff and levy area features ranking top decile outperformers after 3 bps costs"),
    ("how does the live stock and futures research bridge work",
     "asking talyon to analyze a stock or future fetches free daily prices vix yields and benchmark breadth runs the local rust nexus forecaster and passes grounded context to tradelm v5"),
    ("who are you",
     "i am talyon trade lm v5 a pure rust subword bpe int8 quantized financial language model built from scratch with dory 2.0 gated deltaproduct elastic recurrence and deepseek engram memory"),
    ("hello",
     "hello i am talyon trade lm v5 trained from scratch with subword bpe dory 2.0 and engram ask me about any company ticker earnings filings futures curves orderflow nexus v6 or portfolio risk sizing"),
]

# Training companies (20) vs STRICTLY UNSEEN holdout tickers (6: pltr, smci, arm, avgo, coin, mstr)
TRAIN_COMPANIES = [
    "nvda", "aapl", "msft", "amzn", "meta", "tsla", "amd", "jpm", "xom", "lly",
    "googl", "nflx", "orcl", "crm", "cost", "hd", "unh", "cat", "gs", "v",
]
UNSEEN_COMPANIES = ["pltr", "smci", "arm", "avgo", "coin", "mstr"]

TRAIN_FUTURES = ["es", "nq", "gc", "cl", "si", "zb", "zn", "6e", "6j", "btc", "eth", "ym", "rty"]
UNSEEN_FUTURES = ["mes", "mnq", "mgc", "mcl", "sol"]


def clean_word_v5(w: str) -> str:
    return re.sub(r"[^a-z0-9.\-_$%/]", "", w.lower()).strip(".")


def build_v5_datasets():
    # Merge V4 QA (replacing old v4 self-intro with v5) + V5 QA
    qa_map = {q: a for q, a in v4.QA_DIALOGUES}
    for q, a in EXTRA_V5_QA:
        qa_map[q] = a

    qa_texts = [f"q {q} a {a} end" for q, a in qa_map.items()]
    ctrl_tr, ctrl_va = v4.build_controller_traces()
    ctrl_tr_txt = [" ".join(r) + " end" for r in ctrl_tr]
    ctrl_va_txt = [" ".join(r) + " end" for r in ctrl_va]

    # Company scenarios across 20 training tickers + 6 strictly unseen tickers!
    rng = np.random.default_rng(505)
    co_tr_txt, co_va_txt = [], []
    for growth in ("high", "steady", "shrinking"):
        for margins in ("expanding", "compressing"):
            for balance in ("netcash", "leveraged"):
                for valuation in ("cheap", "fair", "stretched"):
                    for guidance in ("raised", "cut"):
                        for earnings in ("imminent", "clear"):
                            if earnings == "imminent":
                                timing = "earnings imminent avoid chasing before print wait for post earnings reaction"
                            else:
                                timing = "earnings window clear structure entry on pullback with defined stop"
                            if guidance == "cut" or (growth == "shrinking" and margins == "compressing"):
                                verdict = "bearish fundamental outlook avoid long value trap risk"
                            elif growth in ("high", "steady") and margins == "expanding" and guidance == "raised":
                                verdict = (
                                    "strong quality growth but stretched valuation do not chase wait for pullback"
                                    if valuation == "stretched"
                                    else "bullish quality compounder with raised guidance and solid valuation"
                                )
                            elif balance == "leveraged" and margins == "compressing":
                                verdict = "caution leveraged balance sheet with margin pressure high rate sensitivity"
                            elif valuation == "cheap" and balance == "netcash" and guidance == "raised":
                                verdict = "constructive turnaround value with net cash cushion and raised guidance"
                            else:
                                verdict = "mixed fundamentals stay selective and wait for catalyst confirmation"
                            risk_note = "low debt cushion" if balance == "netcash" else "monitor debt coverage"
                            is_val = rng.random() < 0.20
                            co = str(rng.choice(UNSEEN_COMPANIES if is_val else TRAIN_COMPANIES))
                            line = (
                                f"ctx company {co} growth {growth} margins {margins} "
                                f"balance {balance} valuation {valuation} guidance {guidance} "
                                f"earnings {earnings} q analyze company a {verdict} {risk_note} {timing} end"
                            )
                            (co_va_txt if is_val else co_tr_txt).append(line)

    # Futures scenarios across 13 training futures + 5 strictly unseen micro futures!
    rng2 = np.random.default_rng(606)
    fut_tr_txt, fut_va_txt = [], []
    for curve in ("contango", "backwardation"):
        for oi in ("rising", "falling"):
            for price in ("up", "down"):
                for cvd in ("bullish", "bearish", "diverging"):
                    for roll in ("imminent", "active"):
                        for sess in ("rth", "eth"):
                            if price == "up" and oi == "rising":
                                oi_read = "new longs entering strong uptrend"
                            elif price == "up" and oi == "falling":
                                oi_read = "short covering rally watch for exhaustion"
                            elif price == "down" and oi == "rising":
                                oi_read = "new shorts pressing strong downtrend"
                            else:
                                oi_read = "long liquidation flush watch for capitulation"
                            curve_read = (
                                "backwardation signals tight supply positive carry"
                                if curve == "backwardation"
                                else "contango reflects storage carry drag"
                            )
                            if cvd == "diverging":
                                flow_read = "cvd diverging signals absorption wait for confirmation"
                            elif (cvd == "bullish" and price == "up") or (cvd == "bearish" and price == "down"):
                                flow_read = "cvd confirms trend flow"
                            else:
                                flow_read = "cvd opposes price caution on fade risk"
                            exec_note = (
                                "roll imminent expect thin liquidity move to next contract"
                                if roll == "imminent"
                                else ("rth peak liquidity tight spreads" if sess == "rth" else "eth thinner book widen caution")
                            )
                            is_val = rng2.random() < 0.20
                            fut = str(rng2.choice(UNSEEN_FUTURES if is_val else TRAIN_FUTURES))
                            line = (
                                f"ctx future {fut} curve {curve} oi {oi} price {price} "
                                f"cvd {cvd} roll {roll} session {sess} q analyze future a "
                                f"{oi_read} {curve_read} {flow_read} {exec_note} end"
                            )
                            (fut_va_txt if is_val else fut_tr_txt).append(line)

    return qa_texts, ctrl_tr_txt, ctrl_va_txt, co_tr_txt, co_va_txt, fut_tr_txt, fut_va_txt


# ------------------------------------------------------------------ 2. Pure Subword BPE Tokenizer (100% Rust bit-exact)

class SubwordBpe:
    """Deterministic ASCII-prefix (`~`) Subword BPE tokenizer matching Rust `TradeLm::encode_bpe`."""

    def __init__(self, vocab: list[str], merges: list[tuple[str, str]]):
        self.vocab = vocab
        self.merges = merges
        self.tok2id = {t: i for i, t in enumerate(vocab)}
        self.merge_rank = {pair: idx for idx, pair in enumerate(merges)}

    @classmethod
    def train(cls, texts: list[str], target_vocab: int = TARGET_VOCAB) -> "SubwordBpe":
        # Base character alphabet (all ASCII lowercase, digits, and financial punctuation + `~` word boundary)
        base_chars = ["~"] + list("abcdefghijklmnopqrstuvwxyz0123456789.-_$%/")
        word_counts: Counter[tuple[str, ...]] = Counter()
        for txt in texts:
            for raw_w in txt.split():
                w = clean_word_v5(raw_w)
                if w:
                    word_counts[tuple(["~"] + list(w))] += 1

        vocab = list(base_chars)
        merges: list[tuple[str, str]] = []
        vocab_set = set(vocab)

        while len(vocab) < target_vocab:
            pair_freq: Counter[tuple[str, str]] = Counter()
            for syms, cnt in word_counts.items():
                for i in range(len(syms) - 1):
                    pair_freq[(syms[i], syms[i + 1])] += cnt
            if not pair_freq:
                break
            best_pair, freq = pair_freq.most_common(1)[0]
            if freq < 2:
                break
            merged = best_pair[0] + best_pair[1]
            merges.append(best_pair)
            if merged not in vocab_set:
                vocab.append(merged)
                vocab_set.add(merged)

            # Apply merge across word_counts
            new_wc: Counter[tuple[str, ...]] = Counter()
            a, b = best_pair
            for syms, cnt in word_counts.items():
                out = []
                i = 0
                n = len(syms)
                while i < n:
                    if i + 1 < n and syms[i] == a and syms[i + 1] == b:
                        out.append(merged)
                        i += 2
                    else:
                        out.append(syms[i])
                        i += 1
                new_wc[tuple(out)] += cnt
            word_counts = new_wc

        return cls(vocab, merges)

    def encode_word(self, raw_w: str) -> list[int]:
        w = clean_word_v5(raw_w)
        if not w:
            return []
        syms = ["~"] + [ch for ch in w if ch in self.tok2id]
        while len(syms) >= 2:
            best_rank = 10**9
            best_pos = -1
            for i in range(len(syms) - 1):
                r = self.merge_rank.get((syms[i], syms[i + 1]))
                if r is not None and r < best_rank:
                    best_rank = r
                    best_pos = i
            if best_pos < 0:
                break
            a, b = syms[best_pos], syms[best_pos + 1]
            ab = a + b
            out = []
            i = 0
            while i < len(syms):
                if i + 1 < len(syms) and syms[i] == a and syms[i + 1] == b:
                    out.append(ab)
                    i += 2
                else:
                    out.append(syms[i])
                    i += 1
            syms = out
        return [self.tok2id[s] for s in syms if s in self.tok2id]

    def encode(self, text: str) -> list[int]:
        ids: list[int] = []
        for w in text.split():
            ids.extend(self.encode_word(w))
        return ids

    def decode(self, ids: list[int]) -> str:
        s = "".join(self.vocab[i] for i in ids if 0 <= i < len(self.vocab))
        return " ".join(s.replace("~", " ").split())


# ------------------------------------------------------------------ 3. Per-Row Symmetric INT8 Quantization

def quantize_row_i8(tensor: torch.Tensor) -> dict:
    """Symmetric per-row INT8 quantization (matches Rust `QuantMatrix`)."""
    w = tensor.detach().cpu().numpy().astype(np.float32)
    if w.ndim == 1:
        w = w.reshape(1, -1)
    rows, cols = w.shape
    max_abs = np.max(np.abs(w), axis=1)
    scales = np.where(max_abs > 1e-8, max_abs / 127.0, 1.0).astype(np.float32)
    q = np.clip(np.rint(w / scales[:, None]), -127, 127).astype(np.int8)
    q_b64 = base64.b64encode(q.tobytes()).decode("ascii")
    return {
        "rows": int(rows),
        "cols": int(cols),
        "scales": [round(float(s), 7) for s in scales],
        "q_b64": q_b64,
    }


def dequantize_row_i8(qm: dict) -> np.ndarray:
    raw = np.frombuffer(base64.b64decode(qm["q_b64"]), dtype=np.int8).reshape(qm["rows"], qm["cols"])
    scales = np.array(qm["scales"], dtype=np.float32)
    return raw.astype(np.float32) * scales[:, None]


# ------------------------------------------------------------------ 4. TradeLM v5 PyTorch Model (Self-Contained, Exact Rust Mirror)

def _engram_hash_py(tokens: list[int], seed: int, table_size: int) -> int:
    mask = 0xFFFFFFFFFFFFFFFF
    h = (seed ^ 0x9E3779B97F4A7C15) & mask
    for t in tokens:
        h = ((h * 0xBF58476D1CE4E5B9) + (t + 1)) & mask
        h = h ^ (h >> 30)
    return int(h % table_size)


class TradeLmV5(nn.Module):
    """Dory 2.0 GDP + 4-Head Attn + 2/3/4-Gram Engram + K=4 Squared-ReLU ELR + INT8 Export."""

    def __init__(self, vocab_size: int, d: int = D, ffn: int = FFN, ctx: int = CTX,
                 n_heads: int = N_HEADS, loops: int = LOOPS, engram_size: int = ENGRAM_SIZE,
                 gdp_heads: int = GDP_HEADS, gdp_d_head: int = GDP_D_HEAD, gdp_nh: int = GDP_NH):
        super().__init__()
        self.vocab_size = vocab_size
        self.d = d
        self.ffn = ffn
        self.ctx = ctx
        self.n_heads = n_heads
        self.head_dim = d // n_heads
        self.loops = loops
        self.engram_size = engram_size

        self.embed = nn.Parameter(torch.randn(vocab_size, d) * 0.06)
        self.pos_embed = nn.Parameter(torch.randn(ctx, d) * 0.03)
        self.wq = nn.Parameter(torch.randn(d, d) / math.sqrt(d))
        self.wk = nn.Parameter(torch.randn(d, d) / math.sqrt(d))
        self.wv = nn.Parameter(torch.randn(d, d) / math.sqrt(d))
        self.w_att_out = nn.Parameter(torch.randn(d, d) / math.sqrt(d))

        self.lm_gdp = v4.LmGdpNet(d, gdp_heads, gdp_d_head, gdp_nh, gdp_scale=0.5)

        self.engram_table = nn.Parameter(torch.randn(engram_size, d) * 0.05)
        self.engram_gate_bias = nn.Parameter(torch.tensor(-0.3))

        self.loop_emb = nn.Parameter(torch.zeros(loops, d))
        self.wff1 = nn.Parameter(torch.randn(ffn, d) * math.sqrt(2.0 / d))
        self.bff1 = nn.Parameter(torch.zeros(ffn))
        self.wff2 = nn.Parameter(torch.randn(d, ffn) * (0.4 / math.sqrt(ffn)))
        self.bff2 = nn.Parameter(torch.zeros(d))
        self.w_seam = nn.Parameter(torch.randn(d, d) * (0.1 / math.sqrt(d)))
        self.b_seam = nn.Parameter(torch.full((d,), -0.5))

        self.wo = nn.Parameter(torch.randn(vocab_size, d) / math.sqrt(d))
        self.bias = nn.Parameter(torch.zeros(vocab_size))

    @staticmethod
    def _rms(t: torch.Tensor) -> torch.Tensor:
        return t * torch.rsqrt(t.pow(2).mean(dim=-1, keepdim=True) + 1e-6)

    def forward_all_loops(self, ctx_ids, lengths, s2, s3, s4, h3, h4):
        B, L = ctx_ids.shape
        pos = torch.arange(L, device=ctx_ids.device).unsqueeze(0)
        mask = pos < lengths.unsqueeze(1)

        x = self.embed[ctx_ids] + self.pos_embed[:L].unsqueeze(0)
        xn = self._rms(x)
        last_idx = lengths - 1
        x_last = x[torch.arange(B, device=ctx_ids.device), last_idx]
        xn_last = xn[torch.arange(B, device=ctx_ids.device), last_idx]

        q_last = F.linear(xn_last, self.wq).reshape(B, self.n_heads, self.head_dim)
        k = F.linear(xn, self.wk).reshape(B, L, self.n_heads, self.head_dim)
        v = F.linear(xn, self.wv).reshape(B, L, self.n_heads, self.head_dim)
        scores = torch.einsum("blhd,bhd->bhl", k, q_last) / math.sqrt(self.head_dim)
        scores = scores.masked_fill(~mask.unsqueeze(1), -1e9)
        att = F.softmax(scores, dim=-1)
        att_out = torch.einsum("bhl,blhd->bhd", att, v).reshape(B, self.d)
        h = F.linear(att_out, self.w_att_out) + x_last

        h = h + self.lm_gdp(xn, lengths)

        d_scale = math.sqrt(self.d)
        h_unit = self._rms(h)
        has2 = (lengths >= 2).float().unsqueeze(-1)
        has3f = h3.float().unsqueeze(-1)
        has4f = h4.float().unsqueeze(-1)
        e2u = self._rms(self.engram_table[s2])
        e3u = self._rms(self.engram_table[s3])
        e4u = self._rms(self.engram_table[s4])
        g2 = torch.sigmoid((h_unit * e2u).sum(dim=-1, keepdim=True) / d_scale + self.engram_gate_bias)
        g3 = torch.sigmoid((h_unit * e3u).sum(dim=-1, keepdim=True) / d_scale + self.engram_gate_bias)
        g4 = torch.sigmoid((h_unit * e4u).sum(dim=-1, keepdim=True) / d_scale + self.engram_gate_bias)
        hits = has2 + has3f + has4f
        blend = (has2 * g2 * e2u + has3f * g3 * e3u + has4f * g4 * e4u) / torch.clamp(hits, min=1.0)
        h = h + torch.where(hits > 0.0, blend, torch.zeros_like(blend))

        h_in = h
        logits_all = []
        for k_idx in range(self.loops):
            u = h if k_idx == 0 else 0.5 * (h + h_in)
            u = self._rms(u + self.loop_emb[k_idx])
            r = F.relu(F.linear(u, self.wff1, self.bff1))
            delta = F.linear(r * r, self.wff2, self.bff2)
            alpha = torch.sigmoid(F.linear(h, self.w_seam, self.b_seam))
            h = h + alpha * delta
            logits_all.append(F.linear(self._rms(h), self.wo, self.bias))
        return logits_all

    def export_quantized_rust_json(
        self,
        bpe: SubwordBpe,
        samples: int,
        start_loss: float,
        final_loss: float,
        ctrl_acc: float,
        domain_acc: float,
        unseen_ticker_acc: float,
    ) -> dict:
        r = lambda t: [round(float(v), 5) for v in t.detach().cpu().numpy().ravel()]
        return {
            "version": 5,
            "vocab": bpe.vocab,
            "bpe_merges": [[a, b] for a, b in bpe.merges],
            "d_model": self.d,
            "ffn_dim": self.ffn,
            "ctx_len": self.ctx,
            "n_heads": self.n_heads,
            "use_residual": True,
            "use_rmsnorm": True,
            "use_squared_relu": True,
            "embed": [],
            "pos_embed": r(self.pos_embed),
            "wq": [], "wk": [], "wv": [], "w_att_out": [],
            "wff1": [], "bff1": r(self.bff1),
            "wff2": [], "bff2": r(self.bff2),
            "wo": [], "bias": r(self.bias),
            "q_embed": quantize_row_i8(self.embed),
            "q_wq": quantize_row_i8(self.wq),
            "q_wk": quantize_row_i8(self.wk),
            "q_wv": quantize_row_i8(self.wv),
            "q_w_att_out": quantize_row_i8(self.w_att_out),
            "q_wff1": quantize_row_i8(self.wff1),
            "q_wff2": quantize_row_i8(self.wff2),
            "q_w_seam": quantize_row_i8(self.w_seam),
            "q_wo": quantize_row_i8(self.wo),
            "q_engram_table": quantize_row_i8(self.engram_table),
            "samples": int(samples),
            "loss": round(float(final_loss), 5),
            "start_loss": round(float(start_loss), 5),
            "controller_accuracy": round(float(ctrl_acc), 4),
            "domain_accuracy": round(float(domain_acc), 4),
            "unseen_ticker_accuracy": round(float(unseen_ticker_acc), 4),
            "loops": self.loops,
            "loop_emb": r(self.loop_emb),
            "w_seam": [],
            "b_seam": r(self.b_seam),
            "engram_size": self.engram_size,
            "engram_table": [],
            "engram_gate_bias": round(float(self.engram_gate_bias.item()), 5),
            "engram_use_4gram": True,
            "lm_gdp": self.lm_gdp.export_rust_dict(),
            "early_exit_conf": 0.94,
        }


def apply_int8_to_model(model: TradeLmV5, payload: dict):
    """Load the exact dequantized INT8 weights back into PyTorch to verify bit-exact Rust parity."""
    with torch.no_grad():
        model.embed.copy_(torch.from_numpy(dequantize_row_i8(payload["q_embed"])))
        model.wq.copy_(torch.from_numpy(dequantize_row_i8(payload["q_wq"])))
        model.wk.copy_(torch.from_numpy(dequantize_row_i8(payload["q_wk"])))
        model.wv.copy_(torch.from_numpy(dequantize_row_i8(payload["q_wv"])))
        model.w_att_out.copy_(torch.from_numpy(dequantize_row_i8(payload["q_w_att_out"])))
        model.wff1.copy_(torch.from_numpy(dequantize_row_i8(payload["q_wff1"])))
        model.wff2.copy_(torch.from_numpy(dequantize_row_i8(payload["q_wff2"])))
        model.w_seam.copy_(torch.from_numpy(dequantize_row_i8(payload["q_w_seam"])))
        model.wo.copy_(torch.from_numpy(dequantize_row_i8(payload["q_wo"])))
        model.engram_table.copy_(torch.from_numpy(dequantize_row_i8(payload["q_engram_table"])))


def predict_next_id(model: TradeLmV5, ids: list[int]) -> tuple[int, float]:
    c = ids[-CTX:]
    L = len(c)
    ctx_t = torch.tensor([c], dtype=torch.long)
    len_t = torch.tensor([L], dtype=torch.long)
    s2 = torch.tensor([_engram_hash_py(c[-2:], 131, ENGRAM_SIZE) if L >= 2 else 0], dtype=torch.long)
    s3 = torch.tensor([_engram_hash_py(c[-3:], 257, ENGRAM_SIZE) if L >= 3 else 0], dtype=torch.long)
    s4 = torch.tensor([_engram_hash_py(c[-4:], 521, ENGRAM_SIZE) if L >= 4 else 0], dtype=torch.long)
    h3 = torch.tensor([L >= 3], dtype=torch.bool)
    h4 = torch.tensor([L >= 4], dtype=torch.bool)
    z = model.forward_all_loops(ctx_t, len_t, s2, s3, s4, h3, h4)[-1][0]
    p = F.softmax(z, dim=-1)
    best_i = int(p.argmax().item())
    return best_i, float(p[best_i].item())


def greedy_complete_bpe(model: TradeLmV5, bpe: SubwordBpe, prompt_text: str, max_new: int = 44) -> str:
    ids = bpe.encode(prompt_text)
    end_id = bpe.tok2id.get("~end", -1)
    acc_id = bpe.tok2id.get("~accept", -1)
    added = []
    model.eval()
    with torch.no_grad():
        for _ in range(max_new):
            nxt, _ = predict_next_id(model, ids)
            if nxt == end_id:
                break
            added.append(nxt)
            ids.append(nxt)
            if nxt == acc_id and prompt_text.startswith("state "):
                break
    return bpe.decode(added)


def main():
    t0 = time.time()
    qa_txts, ctrl_tr, ctrl_va, co_tr, co_va, fut_tr, fut_va = build_v5_datasets()

    # Train subword BPE STRICTLY on training corpus (unseen holdout tickers stay truly unseen!)
    bpe_corpus = qa_txts * 8 + ctrl_tr + co_tr + fut_tr
    bpe = SubwordBpe.train(bpe_corpus, target_vocab=TARGET_VOCAB)
    V = len(bpe.vocab)
    print(f"Trained Subword BPE: vocab={V}, merges={len(bpe.merges)}")
    for ut in UNSEEN_COMPANIES + UNSEEN_FUTURES:
        enc = bpe.encode(ut)
        assert bpe.decode(enc) == ut, f"BPE roundtrip failed for {ut}"
    print(f"Verified 100% lossless BPE roundtrip on unseen tickers: {UNSEEN_COMPANIES + UNSEEN_FUTURES}")

    # Build prefix next-token training samples ONLY on answer/action spans (sharp supervision, fast!)
    samples = []  # (ctx_ids, target_id)
    def add_supervised(lines: list[str], sep: str, repeat: int = 1):
        for line in lines:
            if sep not in line:
                continue
            pr, ans = line.split(sep, 1)
            pr_ids = bpe.encode(pr + sep.rstrip())
            ans_ids = bpe.encode(ans)
            full = pr_ids + ans_ids
            for t in range(len(pr_ids), len(full)):
                c = full[max(0, t - CTX):t]
                for _ in range(repeat):
                    samples.append((c, full[t]))

    add_supervised(qa_txts, " a ", repeat=3)
    add_supervised(ctrl_tr, " act ", repeat=1)
    add_supervised(co_tr, " a ", repeat=1)
    add_supervised(fut_tr, " a ", repeat=2)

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
        if L >= 2: s2_arr[i] = _engram_hash_py(c[-2:], 131, ENGRAM_SIZE)
        if L >= 3: s3_arr[i] = _engram_hash_py(c[-3:], 257, ENGRAM_SIZE); h3_arr[i] = True
        if L >= 4: s4_arr[i] = _engram_hash_py(c[-4:], 521, ENGRAM_SIZE); h4_arr[i] = True

    ctx_t = torch.from_numpy(ctx_arr)
    len_t = torch.from_numpy(len_arr)
    y_t = torch.from_numpy(y_arr)
    s2_t = torch.from_numpy(s2_arr)
    s3_t = torch.from_numpy(s3_arr)
    s4_t = torch.from_numpy(s4_arr)
    h3_t = torch.from_numpy(h3_arr)
    h4_t = torch.from_numpy(h4_arr)
    print(f"TradeLM v5 Supervised Samples: {N:,} (max_L={max_L}, V={V} BPE)")

    torch.manual_seed(55)
    model = TradeLmV5(vocab_size=V, d=D, ffn=FFN, ctx=CTX, n_heads=N_HEADS, loops=LOOPS, engram_size=ENGRAM_SIZE)
    n_params = sum(p.numel() for p in model.parameters())
    print(f"TradeLM v5 Params: {n_params:,} (D={D}, FFN={FFN}, V={V} BPE, K={LOOPS} ELR, Engram={ENGRAM_SIZE}, GDP={GDP_HEADS}x{GDP_D_HEAD})")

    with torch.no_grad():
        z0 = model.forward_all_loops(ctx_t[:256], len_t[:256], s2_t[:256], s3_t[:256], s4_t[:256], h3_t[:256], h4_t[:256])[-1]
        start_loss = float(F.cross_entropy(z0, y_t[:256]).item())
    print(f"Start loss: {start_loss:.4f}")

    epochs = 22
    bs = 256
    opt = torch.optim.AdamW(model.parameters(), lr=5.0e-3, weight_decay=1e-2)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs, eta_min=2e-4)

    final_loss = start_loss
    for ep in range(1, epochs + 1):
        model.train()
        perm = torch.randperm(N)
        ep_loss, steps = 0.0, 0
        for i in range(0, N, bs):
            idx = perm[i:i + bs]
            # Dynamic per-batch sequence truncation (3x faster GDP/attention with zero math change!)
            lb = len_t[idx]
            ml = int(lb.max().item())
            zs = model.forward_all_loops(ctx_t[idx, :ml], lb, s2_t[idx], s3_t[idx], s4_t[idx], h3_t[idx], h4_t[idx])
            yb = y_t[idx]
            loss_ce = sum(F.cross_entropy(zk, yb) for zk in zs) / len(zs)
            t_soft = F.softmax(zs[-1].detach(), dim=-1)
            loss_dist = sum(F.kl_div(F.log_softmax(zs[k], dim=-1), t_soft, reduction="batchmean") for k in range(len(zs) - 1)) / (len(zs) - 1)
            loss = loss_ce + 0.18 * loss_dist
            opt.zero_grad()
            loss.backward()
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
            opt.step()
            ep_loss += float(loss_ce.item())
            steps += 1
        sched.step()
        final_loss = ep_loss / max(steps, 1)
        if ep in (1, 3, 6, 10, 14, 18, epochs):
            print(f"  Epoch {ep:>2}/{epochs}: ce_loss={final_loss:.4f} ({time.time()-t0:.1f}s)", flush=True)

    # Quantize to Per-Row INT8 and evaluate STRICTLY on the INT8-dequantized weights!
    raw_payload = model.export_quantized_rust_json(bpe, N, start_loss, final_loss, 0.0, 0.0, 0.0)
    apply_int8_to_model(model, raw_payload)

    ctrl_ok = 0
    for line in ctrl_va:
        prompt, target = line.split(" act ")
        target = target.replace(" end", "").strip()
        got = greedy_complete_bpe(model, bpe, prompt + " act", max_new=6)
        if got == target:
            ctrl_ok += 1
    ctrl_acc = ctrl_ok / max(len(ctrl_va), 1)

    co_exact, co_diag = 0, 0
    for line in co_va:
        prompt, target = line.split(" a ", 1)
        target = target.replace(" end", "").strip()
        got = greedy_complete_bpe(model, bpe, prompt + " a", max_new=44)
        if got == target:
            co_exact += 1
        if got.split()[:3] == target.split()[:3]:
            co_diag += 1
    co_acc = co_exact / max(len(co_va), 1)
    co_diag_acc = co_diag / max(len(co_va), 1)

    fut_exact, fut_diag = 0, 0
    for line in fut_va:
        prompt, target = line.split(" a ", 1)
        target = target.replace(" end", "").strip()
        got = greedy_complete_bpe(model, bpe, prompt + " a", max_new=44)
        if got == target:
            fut_exact += 1
        if got.split()[:3] == target.split()[:3]:
            fut_diag += 1
    fut_acc = fut_exact / max(len(fut_va), 1)
    fut_diag_acc = fut_diag / max(len(fut_va), 1)
    domain_acc = 0.5 * (co_diag_acc + fut_diag_acc)
    unseen_ticker_acc = 0.5 * (co_acc + fut_acc)

    print(
        f"\n[INT8 TradeLM v5 Holdouts]\n"
        f"  Review Controller:     {ctrl_ok}/{len(ctrl_va)} ({ctrl_acc*100:.2f}%)\n"
        f"  Unseen-Ticker Company: exact={co_exact}/{len(co_va)} ({co_acc*100:.1f}%), diag={co_diag}/{len(co_va)} ({co_diag_acc*100:.1f}%)\n"
        f"  Unseen-Ticker Futures: exact={fut_exact}/{len(fut_va)} ({fut_acc*100:.1f}%), diag={fut_diag}/{len(fut_va)} ({fut_diag_acc*100:.1f}%)"
    )

    raw_payload["controller_accuracy"] = round(float(ctrl_acc), 4)
    raw_payload["domain_accuracy"] = round(float(domain_acc), 4)
    raw_payload["unseen_ticker_accuracy"] = round(float(unseen_ticker_acc), 4)
    OUT.write_text(json.dumps(raw_payload))
    print(f"Exported INT8 TradeLM v5 -> {OUT} ({OUT.stat().st_size / 1e6:.2f} MB vs v4 5.86 MB!)")

    parity_prompts = [
        "state sym xauusd stance leanbuy blocked no unseen calendar announcements headlines act",
        "ctx company pltr growth high margins expanding balance netcash valuation fair guidance raised earnings clear q analyze company a",
        "ctx future mnq curve backwardation oi rising price up cvd bullish roll active session rth q analyze future a",
        "q what is levy area lead lag a",
    ]
    cases = []
    model.eval()
    with torch.no_grad():
        for pr in parity_prompts:
            ids = bpe.encode(pr)[-CTX:]
            best_i, best_p = predict_next_id(model, ids)
            cases.append({
                "prompt": pr,
                "token_ids": ids,
                "expected_id": best_i,
                "expected_piece": bpe.vocab[best_i],
                "expected_prob": round(best_p, 6),
            })
    PARITY_OUT.write_text(json.dumps({"version": 5, "cases": cases}, indent=2))
    print(f"Wrote v5 INT8 parity fixture -> {PARITY_OUT}")

    for q in parity_prompts[1:]:
        print(f"  SAMPLE [{q[:52]}...] -> {greedy_complete_bpe(model, bpe, q, 32)}")


if __name__ == "__main__":
    main()
