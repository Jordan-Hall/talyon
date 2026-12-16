#!/usr/bin/env python3
"""Chat directly with the locally-trained Talyon small trading LLM (`data/models/trade_lm.json`).

Usage:
  python tools/chat_trade_lm.py "how does the gold m5 quick scalp work"
  python tools/chat_trade_lm.py          # interactive chat loop
"""

from __future__ import annotations

import json
import math
import re
import sys
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parent.parent
MODEL_PATH = ROOT / "data" / "models" / "trade_lm.json"


def tokenize(text: str) -> list[str]:
    out = []
    for w in text.split():
        w = re.sub(r"[^a-z0-9.]", "", w.lower()).strip(".")
        if w:
            out.append(w)
    return out


class LocalTradeLm:
    def __init__(self, path: Path = MODEL_PATH):
        raw = json.loads(path.read_text(encoding="utf-8"))
        self.vocab: list[str] = raw["vocab"]
        self.w2i = {w: i for i, w in enumerate(self.vocab)}
        self.V = len(self.vocab)
        self.D = int(raw.get("d_model", 16))
        self.FFN = int(raw.get("ffn_dim", 0))
        self.CTX = int(raw.get("ctx_len", 8))
        self.use_residual = bool(raw.get("use_residual", False))
        self.embed = np.array(raw["embed"], dtype=np.float64).reshape(self.V, self.D)
        pe = raw.get("pos_embed") or []
        self.pos_embed = np.array(pe, dtype=np.float64).reshape(self.CTX, self.D) if pe else np.zeros((self.CTX, self.D))
        self.wq = np.array(raw["wq"], dtype=np.float64).reshape(self.D, self.D)
        self.wk = np.array(raw["wk"], dtype=np.float64).reshape(self.D, self.D)
        self.wv = np.array(raw["wv"], dtype=np.float64).reshape(self.D, self.D)
        self.has_ffn = self.FFN > 0 and bool(raw.get("wff1"))
        if self.has_ffn:
            self.wff1 = np.array(raw["wff1"], dtype=np.float64).reshape(self.FFN, self.D)
            self.bff1 = np.array(raw["bff1"], dtype=np.float64)
            self.wff2 = np.array(raw["wff2"], dtype=np.float64).reshape(self.D, self.FFN)
            self.bff2 = np.array(raw["bff2"], dtype=np.float64)
        self.wo = np.array(raw["wo"], dtype=np.float64).reshape(self.V, self.D)
        self.bias = np.array(raw["bias"], dtype=np.float64)
        self.meta = {
            "params": raw.get("params", 0),
            "loss": raw.get("loss", 0.0),
            "controller_accuracy": raw.get("controller_accuracy", 0.0),
        }

    def forward_probs(self, ctx: list[int]) -> np.ndarray:
        n = len(ctx)
        x = self.embed[ctx] + self.pos_embed[:n]
        q_last = self.wq @ x[-1]
        k = x @ self.wk.T
        val = x @ self.wv.T
        scores = (k @ q_last) / math.sqrt(self.D)
        scores -= scores.max()
        att = np.exp(scores)
        att /= att.sum() + 1e-12
        mixed = att @ val
        h = mixed + x[-1] if self.use_residual else mixed
        if self.has_ffn:
            ff = np.maximum(0.0, self.wff1 @ h + self.bff1)
            h = h + (self.wff2 @ ff + self.bff2)
        logits = self.wo @ h + self.bias
        logits -= logits.max()
        p = np.exp(logits)
        return p / (p.sum() + 1e-12)

    def ask(self, question: str, max_words: int = 48) -> str:
        toks = tokenize(question)
        if not question.strip().lower().startswith("state ") and not question.strip().lower().startswith("q "):
            toks = ["q"] + toks + ["a"]
        ctx = [self.w2i[w] for w in toks if w in self.w2i][-self.CTX:]
        if not ctx:
            ctx = [self.w2i.get("q", 0), self.w2i.get("hello", 0), self.w2i.get("a", 0)]
        out = []
        for _ in range(max_words):
            p = self.forward_probs(ctx)
            nxt = int(np.argmax(p))
            w = self.vocab[nxt]
            if w == "end":
                break
            out.append(w)
            if w == "accept":
                break
            ctx = (ctx + [nxt])[-self.CTX:]
        return " ".join(out)


def main():
    lm = LocalTradeLm()
    if len(sys.argv) > 1:
        q = " ".join(sys.argv[1:])
        print(lm.ask(q))
        return
    print(f"Talyon Local TradeLM ({lm.meta['params']:,} params, loss={lm.meta['loss']:.4f}, ctrl_acc={lm.meta['controller_accuracy']*100:.1f}%)")
    print("Type a trading question (or 'quit' to exit):")
    while True:
        try:
            q = input("\nyou> ").strip()
        except EOFError:
            break
        if not q or q.lower() in ("quit", "exit"):
            break
        print(f"lm > {lm.ask(q)}")


if __name__ == "__main__":
    main()
