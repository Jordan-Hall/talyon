#!/usr/bin/env python3
"""Train Talyon TradeLM v4 — From-Scratch Local Trading, Company & Futures LLM.

Exact PyTorch mirror of `crates/talyon-core/src/trade_lm.rs` v4:
  - 4-Head Causal Self-Attention (`D=160, n_heads=4, CTX=96`) with Pre-RMSNorm & `w_att_out`
  - Parallel Dory 2.0 Gated DeltaProduct (GDP) associative state-space branch (`4 heads x d_head=4, n_h=2`)
  - DeepSeek Multi-Head Engram O(1) 2-gram, 3-gram & 4-gram conditional memory (`512 slots x 160`)
  - Dory 2.0 Elastic Latent Recurrence (`K=4` shared Squared-ReLU FFN `FFN=320`, input reinjection,
    loop-index embeddings, Adaptive-Delta Gated Seam, Depth Distillation `k=1..3 -> k+1`)
  - TokenSpeed `K=1` early-exit (`early_exit_conf=0.94`) for ~2-3x faster deterministic token generation

Capabilities trained 100% from scratch & verified on strictly unseen holdouts:
  1. Review Controller Routing (`fetch calendar | fetch announcements | fetch headlines | accept`)
  2. Grounded Company Fundamental Analyst (`ctx company ... q ... a ...`): growth, margins,
     balance sheet, valuation, guidance & earnings risk synthesis on unseen combinations
  3. Grounded Futures & Microstructure Analyst (`ctx future ... q ... a ...`): term structure
     (contango/backwardation), Open Interest x Price 4-quadrant matrix, CVD, roll risk & session
  4. Rich Q&A Desk Assistant: equities fundamentals, CME/COMEX/crypto futures specs & roll mechanics,
     Nexus v5 architecture, Bellman AI exits, small-account ($50-$5k) sizing & partials, macro drivers!
"""
from __future__ import annotations

import itertools
import json
import math
import re
import time
from collections import Counter
from pathlib import Path

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

torch.set_num_threads(4)

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "data" / "models" / "trade_lm.json"
PARITY_OUT = ROOT / "data" / "models" / "_trade_lm_parity.json"

D = 160
FFN = 320
CTX = 96
N_HEADS = 4
LOOPS = 4
ENGRAM_SIZE = 512
GDP_HEADS = 4
GDP_D_HEAD = 4
GDP_NH = 2

# ------------------------------------------------------------------ 1. Rich Multi-Domain Q&A Corpus

QA_DIALOGUES = [
    # --- COMPANY / EQUITIES FUNDAMENTAL ANALYSIS ---
    ("how do i analyze a company before buying its stock",
     "check five pillars first revenue growth and margin trend second free cash flow and balance sheet debt third valuation like forward pe and ev ebitda versus peers fourth management guidance and upcoming earnings date and fifth higher timeframe price structure so fundamentals and trend agree"),
    ("what makes a high quality company",
     "a high quality company shows consistent revenue growth expanding gross and operating margins strong free cash flow conversion high return on invested capital low net debt and a durable competitive moat"),
    ("what is a value trap in stocks",
     "a value trap looks cheap on trailing pe but has shrinking revenue compressing margins heavy debt or weak free cash flow never buy a low pe alone without checking whether earnings and guidance are stabilizing"),
    ("how does earnings affect a stock trade",
     "holding a short term trade into an earnings print carries gap risk beyond your stop loss and implied volatility crush after the release either size down dramatically or wait for the post earnings trend and guidance reaction"),
    ("what is post earnings announcement drift",
     "post earnings announcement drift happens when a company beats revenue and earnings and raises guidance causing institutions to accumulate shares over days and weeks after the initial gap"),
    ("what is more important eps beat or guidance",
     "forward guidance matters more than backward eps a company can beat last quarter eps and still sell off sharply if management cuts next quarter revenue or margin guidance"),
    ("how do i read free cash flow",
     "free cash flow is operating cash flow minus capital expenditures strong positive free cash flow funds buybacks dividends and debt reduction while persistent negative cash flow warns of share dilution or refinancing risk"),
    ("how does debt affect a company",
     "compare net debt to ebitda and interest coverage high floating rate debt squeezes earnings when interest rates stay elevated while net cash companies stay resilient through macro slowdowns"),
    ("what is pe ratio and forward pe",
     "pe ratio divides share price by earnings per share forward pe uses expected next twelve months earnings compare forward pe against growth rate via peg ratio and against sector peers rather than in isolation"),
    ("what is ev to ebitda used for",
     "enterprise value to ebitda measures total business value including debt minus cash relative to core operating cash earnings making it better than pe for comparing leveraged industrial energy or telecom companies"),
    ("why do gross margins matter for a company",
     "expanding gross margins prove pricing power and scale advantage while falling gross margins warn of rising input costs discounting or intensifying competition"),
    ("how do interest rates impact tech and growth companies",
     "higher real yields raise the discount rate on distant future cash flows weighing on high multiple growth stocks while falling yields expand valuation multiples for profitable tech leaders"),
    ("what should i check in a company filing or announcement",
     "watch for revenue guidance revisions margin outlook share offerings or dilution debt refinancing insider buying or selling regulatory probes and major customer contract wins"),
    ("what is share dilution",
     "share dilution happens when a company issues new stock or heavy stock based compensation reducing each existing shareholder claim on earnings and often capping rallies"),
    ("how do i combine company fundamentals with technical entries",
     "use fundamentals to pick strong businesses with raised guidance and clean balance sheets then wait for technical pullbacks above key moving averages or post earnings consolidation breakouts with defined stop loss"),

    # --- FUTURES CONTRACTS, TERM STRUCTURE, SPECS & MICROSTRUCTURE ---
    ("how do futures contracts work",
     "a futures contract is a standardized exchange traded agreement to buy or sell an underlying index commodity currency or rate at a set future expiration with central clearing daily mark to market and transparent level 2 order book depth"),
    ("what is the difference between es and mes futures",
     "es is the standard emini sp500 future at 50 dollars per index point or 12.50 per tick while mes is the micro contract at 5 dollars per point or 1.25 per tick making mes ideal for small accounts and precise scaling"),
    ("what is the difference between nq and mnq futures",
     "nq is the emini nasdaq 100 future at 20 dollars per point or 5 dollars per quarter point tick while mnq is one tenth the size at 2 dollars per point or 0.50 per tick"),
    ("what is the difference between gc and mgc gold futures",
     "comex gc gold represents 100 troy ounces at 10 dollars per 0.10 tick while mgc micro gold represents 10 ounces at 1 dollar per tick allowing small accounts to trade real comex depth with tight risk control"),
    ("what is contango in futures",
     "contango means longer dated futures trade above spot or front month due to storage financing and insurance costs creating negative roll yield for passive long holders when rolling forward"),
    ("what is backwardation in futures",
     "backwardation means front month futures trade above later expirations signaling tight immediate physical supply strong near term demand and positive roll yield for long positions"),
    ("what is futures basis",
     "basis is futures price minus spot price tracking basis relative to fair carry reveals institutional hedging pressure funding stress or imminent delivery tightness before expiration"),
    ("when should i roll a futures contract",
     "roll to the next active contract when daily volume and open interest shift to the next month typically several sessions before first notice day or expiration to avoid thin liquidity and wider spreads"),
    ("how do i read open interest with price in futures",
     "price up with rising open interest shows fresh longs entering a strong trend price up with falling open interest signals short covering price down with rising open interest shows fresh shorts pressing and price down with falling open interest marks long liquidation"),
    ("what is the cot commitment of traders report",
     "the weekly cot report breaks down futures positioning between commercial hedgers and managed money funds extreme managed money crowding against commercial hedging often warns of exhaustion near major turning points"),
    ("what is the difference between rth and eth in futures",
     "rth is regular trading hours when cash equity or pit liquidity peaks with tightest spreads and strongest institutional flow while eth is extended overnight globex trading which is thinner and more prone to false sweeps"),
    ("how does futures margin work",
     "initial margin is the collateral required to open a contract and maintenance margin is the floor to hold it overnight never size a trade by minimum intraday margin alone size from stop distance and account risk percentage"),
    ("how does crude oil cl future react to eia inventory",
     "larger than expected crude inventory draws tighten near term supply and support cl futures especially in backwardation while surprise builds weigh on price wait for initial volatility spike to clear"),
    ("what are treasury futures zb and zn driven by",
     "treasury bond futures move inversely to yields cooling inflation dovish fed guidance or risk off flight to safety lift zb and zn while hot cpi or heavy auction supply push them lower"),
    ("what is order flow imbalance ofi in futures and crypto",
     "order flow imbalance measures net additions cancellations and executions at the top bid and ask levels positive ofi shows aggressive buying and bid replenishment while negative ofi signals ask pressure and bid depletion"),
    ("what is cvd divergence",
     "cumulative volume delta divergence occurs when price makes a new high while aggressive market buying fails to confirm showing passive limit absorption by larger participants before a reversal"),
    ("what is absorption or an iceberg order",
     "absorption happens when heavy aggressive market orders hit a resting level that keeps refilling without price breaking through signaling a hidden institutional iceberg defending that price"),
    ("what is a liquidity sweep or stop run",
     "a liquidity sweep pushes quickly through obvious swing highs or lows triggering resting stops and then snaps back inside range leaving trapped breakout traders"),

    # --- TALYON NEXUS v5, AI DYNAMIC EXITS, SMALL ACCOUNTS & PARTIALS ---
    ("how does nexus v5 work",
     "nexus v5 combines dory 2.0 temporal gated deltaproduct sequence memory and looped elastic recurrence with static and temporal deepseek engram hash tables tokenspeed early exit temperature calibration and exact bid ask sign equivariance"),
    ("how does ai dynamic exit work",
     "instead of going blind after setting static stop and target nexus exit policy reevaluates every closed bar using live ai probabilities and a bellman continuation value network to cut regime flips early lock profits or trail runners while keeping hard stop strictly monotonic"),
    ("when should i use partials and runners",
     "partials work when position size is at least 0.02 lots so you can close 50 percent at target one move stop to breakeven and trail the runner on tiny micro accounts at 0.01 minimum lot use a clean full exit until equity compounds"),
    ("how should i trade a small 100 to 500 dollar account",
     "protect capital first cap risk per trade at 1 to 3 percent use micro instruments like micro futures or 0.01 fx lots skip any setup where minimum lot exceeds your dollar risk cap and focus on high profit factor h1 and h4 setups"),
    ("do i need comex data to use talyon ai",
     "no nexus v5 works on standard broker candles and free ticks across fx metals indices and crypto while free multi venue crypto level 2 feeds power the pure rust orderflow hft scorer"),
    ("how does the decision engine score a trade",
     "the decision engine checks hard safety blocks first then prioritizes a verified evidence gated per market nexus v5 model over global fallbacks and never sends orders automatically"),
    ("does the ai send orders automatically",
     "no the decision model dynamic exit manager and trading language model never send orders without your explicit confirmation they only score setups flag blocks and recommend risk managed actions"),
    ("when should the desk stand aside",
     "stand aside before high impact news within 5 minutes when quotes are stale over 20 seconds when spread blows out when daily loss limit is reached or when an opposite position is open with hedging off"),
    ("what does hot cpi do to gold",
     "a hotter than expected us cpi print pushes treasury yields and the dollar higher which weighs on gold and tech stocks wait for the initial spike to settle before trading"),
    ("what does cool cpi do to gold",
     "a cooler than expected us cpi print weakens the dollar and lowers real yields which supports gold longs treasury futures and growth equities"),
    ("what does hawkish fed mean",
     "hawkish federal reserve guidance signals higher for longer interest rates strengthening the dollar and pressuring gold bonds and high multiple equities"),
    ("what does dovish fed mean",
     "dovish federal reserve guidance signals rate cuts or easing lowering yields weakening the dollar and supporting gold futures and equities"),
    ("what is triple barrier labeling",
     "triple barrier labeling marks each bar by whether real take profit hits before stop loss within the holding window after spread so the model learns genuine risk adjusted trade outcomes"),
    ("how does the gold m5 quick scalp work",
     "on gold m5 during london and new york hours wait for active volatility above average atr then take ema 9 crossing ema 21 on the right side of vwap with 3 bar flow agreeing and no opposing fair value gap within 1.5 atr"),
    ("why does away from opposing fvg matter",
     "blocking entries directly into an unmitigated opposing fair value gap removes crowded traps and dramatically improves profit factor and drawdown"),
    ("how does smt divergence work",
     "smt divergence spots when one correlated market makes a new extreme while its peer fails to confirm revealing institutional absorption before a reversal"),
    ("what is maker toxicity shield",
     "the maker toxicity shield scores live sweeps order flow imbalance book exhaustion and pulled walls on free level 2 feeds and triggers toxic pause so passive limit orders avoid adverse selection"),
    ("how should we deploy new strategies",
     "always run rolling multi year walk forward validation with real spreads and 2x cost stress first require evidence gate pass then run in alert mode before live risk"),
    ("hello",
     "hello i am talyon trade lm v4 trained from scratch with dory 2.0 and engram ask me about companies earnings valuation futures specs term structure orderflow nexus v5 or small account risk sizing"),
    ("who are you",
     "i am talyon trade lm v4 a local pure rust trading company and futures language model built on dory 2.0 gated deltaproduct elastic recurrence and deepseek engram memory"),
    ("what can you help with",
     "i analyze companies earnings and valuations explain futures contracts contango open interest and orderflow guide the desk review loop and advise on nexus v5 setups and small account risk management"),
]

# ------------------------------------------------------------------ 2. Compositional Company & Futures Context Scenarios (with unseen holdout!)

COMPANIES = ["nvda", "aapl", "msft", "amzn", "meta", "tsla", "amd", "jpm", "xom", "lly"]
FUTURES_SYMS = ["es", "nq", "gc", "mgc", "cl", "si", "zb", "6e", "6j", "btc"]

def build_company_scenarios():
    rng = np.random.default_rng(101)
    rows = []
    for growth in ("high", "steady", "shrinking"):
        for margins in ("expanding", "compressing"):
            for balance in ("netcash", "leveraged"):
                for valuation in ("cheap", "fair", "stretched"):
                    for guidance in ("raised", "cut"):
                        for earnings in ("imminent", "clear"):
                            co = str(rng.choice(COMPANIES))
                            # Grounded institutional fundamental synthesis
                            if earnings == "imminent":
                                timing = "earnings imminent avoid chasing before print wait for post earnings reaction"
                            else:
                                timing = "earnings window clear structure entry on pullback with defined stop"

                            if guidance == "cut" or (growth == "shrinking" and margins == "compressing"):
                                verdict = "bearish fundamental outlook avoid long value trap risk"
                            elif growth in ("high", "steady") and margins == "expanding" and guidance == "raised":
                                if valuation == "stretched":
                                    verdict = "strong quality growth but stretched valuation do not chase wait for pullback"
                                else:
                                    verdict = "bullish quality compounder with raised guidance and solid valuation"
                            elif balance == "leveraged" and margins == "compressing":
                                verdict = "caution leveraged balance sheet with margin pressure high rate sensitivity"
                            elif valuation == "cheap" and balance == "netcash" and guidance == "raised":
                                verdict = "constructive turnaround value with net cash cushion and raised guidance"
                            else:
                                verdict = "mixed fundamentals stay selective and wait for catalyst confirmation"

                            risk_note = (
                                "low debt cushion" if balance == "netcash" else "monitor debt coverage"
                            )
                            ctx = [
                                "ctx", "company", co,
                                "growth", growth, "margins", margins,
                                "balance", balance, "valuation", valuation,
                                "guidance", guidance, "earnings", earnings,
                                "q", "analyze", "company", "a",
                            ]
                            ans = tokenize_line(f"{verdict} {risk_note} {timing}") + ["end"]
                            rows.append(ctx + ans)
    order = rng.permutation(len(rows))
    rows = [rows[i] for i in order]
    cut = int(len(rows) * 0.80)
    return rows[:cut], rows[cut:]


def build_futures_scenarios():
    rng = np.random.default_rng(202)
    rows = []
    for curve in ("contango", "backwardation"):
        for oi in ("rising", "falling"):
            for price in ("up", "down"):
                for cvd in ("bullish", "bearish", "diverging"):
                    for roll in ("imminent", "active"):
                        for sess in ("rth", "eth"):
                            fut = str(rng.choice(FUTURES_SYMS))
                            # Exact 4-quadrant Open Interest x Price diagnosis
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
                            ctx = [
                                "ctx", "future", fut,
                                "curve", curve, "oi", oi, "price", price,
                                "cvd", cvd, "roll", roll, "session", sess,
                                "q", "analyze", "future", "a",
                            ]
                            ans = tokenize_line(f"{oi_read} {curve_read} {flow_read} {exec_note}") + ["end"]
                            rows.append(ctx + ans)
    order = rng.permutation(len(rows))
    rows = [rows[i] for i in order]
    cut = int(len(rows) * 0.80)
    return rows[:cut], rows[cut:]


SYMBOLS = [
    "xauusd", "btcusd", "ethusd", "nas100", "ger40", "sp500",
    "eurusd", "gbpusd", "usdjpy", "usdcad", "eurjpy", "gbpjpy", "audusd",
    "es", "nq", "gc", "mgc", "cl", "nvda", "aapl", "msft",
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


def build_controller_traces():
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


def build_qa_lines():
    lines = []
    stop_w = {"how", "does", "the", "is", "what", "why", "do", "i", "we", "should", "can", "are", "you", "with", "a", "an", "for", "in", "on", "to"}
    for q, a in QA_DIALOGUES:
        qt = tokenize_line(q)
        at = tokenize_line(a)
        lines.append(["q"] + qt + ["a"] + at + ["end"])
        core = [w for w in qt if w not in stop_w]
        if len(core) >= 2 and core != qt:
            lines.append(["q"] + core + ["a"] + at + ["end"])
    return lines


def build_vocab(lines: list[list[str]], max_vocab: int = 1600) -> list[str]:
    cnt = Counter(w for ln in lines for w in ln)
    must = [
        "fetch", "calendar", "headlines", "announcements", "accept",
        "state", "sym", "stance", "blocked", "unseen", "act", "yes", "no", "none",
        "ctx", "company", "future", "analyze", "q", "a", "end",
    ] + SYMBOLS + COMPANIES + FUTURES_SYMS + STANCES + OTHER_UNSEEN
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


def _engram_hash_py(tokens: list[int], seed: int, table_size: int) -> int:
    mask64 = 0xFFFFFFFFFFFFFFFF
    h = (seed ^ 0x9E3779B97F4A7C15) & mask64
    for t in tokens:
        h = (h * 0xBF58476D1CE4E5B9 + (int(t) + 1)) & mask64
        h ^= (h >> 30)
    return int(h % max(table_size, 1))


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


def pack_pairs(pairs):
    n = len(pairs)
    max_l = max(len(c) for c, _ in pairs)
    ctx = np.zeros((n, max_l), dtype=np.int64)
    lens = np.zeros(n, dtype=np.int64)
    tgt = np.zeros(n, dtype=np.int64)
    s2 = np.zeros(n, dtype=np.int64)
    s3 = np.zeros(n, dtype=np.int64)
    s4 = np.zeros(n, dtype=np.int64)
    h3 = np.zeros(n, dtype=np.bool_)
    h4 = np.zeros(n, dtype=np.bool_)
    for i, (c, y) in enumerate(pairs):
        L = len(c)
        ctx[i, :L] = c
        lens[i] = L
        tgt[i] = y
        if L >= 2:
            s2[i] = _engram_hash_py(c[-2:], 131, ENGRAM_SIZE)
        if L >= 3:
            s3[i] = _engram_hash_py(c[-3:], 257, ENGRAM_SIZE)
            h3[i] = True
        if L >= 4:
            s4[i] = _engram_hash_py(c[-4:], 521, ENGRAM_SIZE)
            h4[i] = True
    return (
        torch.from_numpy(ctx), torch.from_numpy(lens), torch.from_numpy(tgt),
        torch.from_numpy(s2), torch.from_numpy(s3), torch.from_numpy(s4),
        torch.from_numpy(h3), torch.from_numpy(h4),
    )


# ------------------------------------------------------------------ 3. PyTorch TradeLM v4 (bit-exact with Rust)

class LmGdpNet(nn.Module):
    """Exact PyTorch mirror of Rust `trade_lm::LmGdpBranch`."""
    def __init__(self, d_model: int = D, n_heads: int = GDP_HEADS, d_head: int = GDP_D_HEAD,
                 n_householder: int = GDP_NH, gdp_scale: float = 0.5):
        super().__init__()
        self.n_heads = n_heads
        self.d_head = d_head
        self.n_householder = n_householder
        self.dim = n_heads * d_head
        self.gdp_scale = gdp_scale

        self.in_proj = nn.Linear(d_model, self.dim, bias=False)
        self.g_proj = nn.Linear(self.dim, n_heads)
        nn.init.constant_(self.g_proj.bias, 1.8)
        self.k_projs = nn.ModuleList([nn.Linear(self.dim, self.dim, bias=False) for _ in range(n_householder)])
        self.v_projs = nn.ModuleList([nn.Linear(self.dim, self.dim, bias=False) for _ in range(n_householder)])
        self.b_projs = nn.ModuleList([nn.Linear(self.dim, n_heads) for _ in range(n_householder)])
        self.q_proj = nn.Linear(self.dim, self.dim, bias=False)
        self.o_proj = nn.Linear(self.dim, self.dim, bias=False)
        self.out_proj = nn.Linear(self.dim, d_model, bias=False)
        nn.init.normal_(self.out_proj.weight, std=0.05)

    def forward(self, xs: torch.Tensor, lengths: torch.Tensor) -> torch.Tensor:
        # xs: (B, L, D), lengths: (B,)
        B, L, _ = xs.shape
        H, dh = self.n_heads, self.d_head
        BH = B * H
        u_all = F.silu(self.in_proj(xs))  # (B, L, dim)
        g_all = torch.sigmoid(self.g_proj(u_all)).reshape(B, L, H)
        ks = [kp(u_all).reshape(B, L, H, dh) for kp in self.k_projs]
        vs = [vp(u_all).reshape(B, L, H, dh) for vp in self.v_projs]
        bs = [1.95 * torch.sigmoid(bp(u_all)).reshape(B, L, H) for bp in self.b_projs]

        S = xs.new_zeros(BH, dh, dh)
        pos = torch.arange(L, device=xs.device)
        for t in range(L):
            active = (t < lengths).unsqueeze(1).expand(B, H).reshape(BH, 1, 1)
            gt = torch.where(active, g_all[:, t].reshape(BH, 1, 1), torch.ones_like(g_all[:, t].reshape(BH, 1, 1)))
            S_next = S * gt
            for br in range(self.n_householder):
                k = ks[br][:, t].reshape(BH, dh)
                v = vs[br][:, t].reshape(BH, dh)
                beta = bs[br][:, t].reshape(BH, 1)
                kn = k / k.norm(dim=-1, keepdim=True).clamp(min=1e-8)
                sk = (S_next * kn.unsqueeze(-2)).sum(dim=-1)
                S_next = S_next + (beta * (v - sk)).unsqueeze(-1) * kn.unsqueeze(-2)
            S = torch.where(active, S_next, S)

        last_idx = lengths - 1
        u_last = u_all[torch.arange(B, device=xs.device), last_idx]
        q_last = self.q_proj(u_last).reshape(BH, dh)
        o_last = self.o_proj(u_last).reshape(BH, dh)
        qn = q_last / q_last.norm(dim=-1, keepdim=True).clamp(min=1e-8)
        y = F.silu(o_last) * (S * qn.unsqueeze(-2)).sum(dim=-1)
        return self.gdp_scale * self.out_proj(y.reshape(B, self.dim))

    def export_rust_dict(self) -> dict:
        r = lambda t: [round(float(v), 5) for v in t.detach().cpu().numpy().ravel()]
        return {
            "n_heads": self.n_heads,
            "d_head": self.d_head,
            "n_householder": self.n_householder,
            "w_in": r(self.in_proj.weight),
            "w_g": r(self.g_proj.weight),
            "b_g": r(self.g_proj.bias),
            "w_k": sum([r(kp.weight) for kp in self.k_projs], []),
            "w_v": sum([r(vp.weight) for vp in self.v_projs], []),
            "w_b": sum([r(bp.weight) for bp in self.b_projs], []),
            "b_b": sum([r(bp.bias) for bp in self.b_projs], []),
            "w_q": r(self.q_proj.weight),
            "w_o": r(self.o_proj.weight),
            "w_out": r(self.out_proj.weight),
            "gdp_scale": float(self.gdp_scale),
        }


class TradeLmV4Net(nn.Module):
    """Exact PyTorch mirror of Rust `trade_lm::TradeLm` v4."""
    def __init__(self, vocab_size: int):
        super().__init__()
        self.vocab_size = vocab_size
        self.d_model = D
        self.ffn_dim = FFN
        self.ctx_len = CTX
        self.n_heads = N_HEADS
        self.head_dim = D // N_HEADS
        self.loops = LOOPS
        self.engram_size = ENGRAM_SIZE

        self.embed = nn.Parameter(torch.randn(vocab_size, D) * 0.06)
        self.pos_embed = nn.Parameter(torch.randn(CTX, D) * 0.03)
        self.wq = nn.Parameter(torch.randn(D, D) / math.sqrt(D))
        self.wk = nn.Parameter(torch.randn(D, D) / math.sqrt(D))
        self.wv = nn.Parameter(torch.randn(D, D) / math.sqrt(D))
        self.w_att_out = nn.Parameter(torch.randn(D, D) / math.sqrt(D))

        self.lm_gdp = LmGdpNet(D, GDP_HEADS, GDP_D_HEAD, GDP_NH, gdp_scale=0.5)

        self.engram_table = nn.Parameter(torch.randn(ENGRAM_SIZE, D) * 0.05)
        self.engram_gate_bias = nn.Parameter(torch.tensor(-0.3))

        self.loop_emb = nn.Parameter(torch.zeros(LOOPS, D))
        self.wff1 = nn.Parameter(torch.randn(FFN, D) * math.sqrt(2.0 / D))
        self.bff1 = nn.Parameter(torch.zeros(FFN))
        self.wff2 = nn.Parameter(torch.randn(D, FFN) * (0.4 / math.sqrt(FFN)))
        self.bff2 = nn.Parameter(torch.zeros(D))
        self.w_seam = nn.Parameter(torch.randn(D, D) * (0.1 / math.sqrt(D)))
        self.b_seam = nn.Parameter(torch.full((D,), -0.5))

        self.wo = nn.Parameter(torch.randn(vocab_size, D) / math.sqrt(D))
        self.bias = nn.Parameter(torch.zeros(vocab_size))

    @staticmethod
    def _rms(t: torch.Tensor) -> torch.Tensor:
        return t * torch.rsqrt(t.pow(2).mean(dim=-1, keepdim=True) + 1e-6)

    def forward_all_loops(self, ctx_ids, lengths, s2, s3, s4, h3, h4):
        B, L = ctx_ids.shape
        pos = torch.arange(L, device=ctx_ids.device).unsqueeze(0)
        mask = pos < lengths.unsqueeze(1)  # (B, L)

        x = self.embed[ctx_ids] + self.pos_embed[:L].unsqueeze(0)  # (B, L, D)
        xn = self._rms(x)
        last_idx = lengths - 1
        x_last = x[torch.arange(B, device=ctx_ids.device), last_idx]
        xn_last = xn[torch.arange(B, device=ctx_ids.device), last_idx]

        # 4-Head Causal Self-Attention
        q_last = F.linear(xn_last, self.wq).reshape(B, N_HEADS, self.head_dim)
        k = F.linear(xn, self.wk).reshape(B, L, N_HEADS, self.head_dim)
        v = F.linear(xn, self.wv).reshape(B, L, N_HEADS, self.head_dim)
        scores = torch.einsum("blhd,bhd->bhl", k, q_last) / math.sqrt(self.head_dim)
        scores = scores.masked_fill(~mask.unsqueeze(1), -1e9)
        att = F.softmax(scores, dim=-1)
        att_out = torch.einsum("bhl,blhd->bhd", att, v).reshape(B, D)
        h = F.linear(att_out, self.w_att_out) + x_last

        # Parallel Dory 2.0 Gated DeltaProduct (GDP) associative memory branch
        h = h + self.lm_gdp(xn, lengths)

        # DeepSeek Engram 2/3/4-gram conditional memory
        d_scale = math.sqrt(D)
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

        # Dory 2.0 Elastic Latent Recurrence (K=4 shared Squared-ReLU FFN + adaptive-delta seam)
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

    @torch.no_grad()
    def complete_tokens(self, prompt_toks: list[str], w2i: dict[str, int], vocab: list[str], max_new: int = 36) -> list[str]:
        ids = [w2i[w] for w in prompt_toks if w in w2i]
        out = []
        for _ in range(max_new):
            c = ids[-CTX:]
            L = len(c)
            ctx_t = torch.tensor([c], dtype=torch.long)
            len_t = torch.tensor([L], dtype=torch.long)
            s2 = torch.tensor([_engram_hash_py(c[-2:], 131, ENGRAM_SIZE) if L >= 2 else 0], dtype=torch.long)
            s3 = torch.tensor([_engram_hash_py(c[-3:], 257, ENGRAM_SIZE) if L >= 3 else 0], dtype=torch.long)
            s4 = torch.tensor([_engram_hash_py(c[-4:], 521, ENGRAM_SIZE) if L >= 4 else 0], dtype=torch.long)
            h3 = torch.tensor([L >= 3], dtype=torch.bool)
            h4 = torch.tensor([L >= 4], dtype=torch.bool)
            z = self.forward_all_loops(ctx_t, len_t, s2, s3, s4, h3, h4)[-1][0]
            nxt = int(z.argmax().item())
            w = vocab[nxt]
            if w == "end":
                break
            out.append(w)
            if w == "accept":
                break
            ids.append(nxt)
        return out


def main():
    t0 = time.time()
    ctrl_tr, ctrl_va = build_controller_traces()
    co_tr, co_va = build_company_scenarios()
    fut_tr, fut_va = build_futures_scenarios()
    qa_lines = build_qa_lines()

    all_lines = ctrl_tr + ctrl_va + co_tr + co_va + fut_tr + fut_va + qa_lines
    vocab = build_vocab(all_lines, max_vocab=1600)
    w2i = {w: i for i, w in enumerate(vocab)}

    # Build balanced training pairs (strictly excluding holdout ctrl_va, co_va, fut_va!)
    p_ctrl = make_pairs(ctrl_tr, w2i, after_marker="act")
    p_co = make_pairs(co_tr, w2i, after_marker="a")
    p_fut = make_pairs(fut_tr, w2i, after_marker="a")
    p_qa = make_pairs(qa_lines, w2i, after_marker="a") * 2  # upweight curated Q&A

    train_pairs = p_ctrl + p_co + p_fut + p_qa
    print(
        f"TradeLM v4 Corpus: vocab={len(vocab)} | pairs: ctrl={len(p_ctrl)} co={len(p_co)} "
        f"fut={len(p_fut)} qa={len(p_qa)} total={len(train_pairs)}",
        flush=True,
    )

    packed = pack_pairs(train_pairs)
    ctx_t, len_t, tgt_t, s2_t, s3_t, s4_t, h3_t, h4_t = packed

    torch.manual_seed(42)
    model = TradeLmV4Net(len(vocab))
    n_params = sum(p.numel() for p in model.parameters())
    print(f"TradeLM v4 Params: {n_params:,} (D={D}, FFN={FFN}, H={N_HEADS}, GDP={GDP_HEADS}x{GDP_D_HEAD}, K={LOOPS}, Engram={ENGRAM_SIZE})", flush=True)

    # Measure initial loss
    model.eval()
    with torch.no_grad():
        sl = []
        for i in range(0, min(len(ctx_t), 2048), 256):
            zs = model.forward_all_loops(ctx_t[i:i+256], len_t[i:i+256], s2_t[i:i+256], s3_t[i:i+256], s4_t[i:i+256], h3_t[i:i+256], h4_t[i:i+256])
            sl.append(float(F.cross_entropy(zs[-1], tgt_t[i:i+256]).item()))
        start_loss = float(np.mean(sl))

    epochs = 28
    bs = 256
    opt = torch.optim.AdamW(model.parameters(), lr=3.5e-3, weight_decay=0.01)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs, eta_min=2e-4)

    n = len(ctx_t)
    last_loss = start_loss
    for ep in range(epochs):
        model.train()
        perm = torch.randperm(n)
        ep_l = 0.0
        steps = 0
        for i in range(0, n, bs):
            b = perm[i:i + bs]
            zs = model.forward_all_loops(ctx_t[b], len_t[b], s2_t[b], s3_t[b], s4_t[b], h3_t[b], h4_t[b])
            yb = tgt_t[b]
            loss = F.cross_entropy(zs[-1], yb)
            # Dory 2.0 Depth Distillation (k=1..3 learn from gt + final loop)
            p_teach = F.softmax(zs[-1].detach(), dim=-1)
            for k in range(len(zs) - 1):
                loss = loss + 0.15 * F.cross_entropy(zs[k], yb) + 0.15 * F.kl_div(
                    F.log_softmax(zs[k], dim=-1), p_teach, reduction="batchmean"
                )
            opt.zero_grad()
            loss.backward()
            torch.nn.utils.clip_grad_norm_(model.parameters(), 2.0)
            opt.step()
            ep_l += float(F.cross_entropy(zs[-1].detach(), yb).item())
            steps += 1
        sched.step()
        last_loss = ep_l / max(steps, 1)
        if (ep + 1) in (1, 5, 10, 15, 20, 28):
            print(f"  ep {ep+1:>2}/{epochs}: loss={last_loss:.4f} ({time.time()-t0:.1f}s)", flush=True)

    # Strict unseen holdout evaluations!
    model.eval()
    ctrl_ok = 0
    for tr in ctrl_va:
        ai = tr.index("act")
        pred = model.complete_tokens(tr[:ai + 1], w2i, vocab, max_new=2)
        if pred == tr[ai + 1:]:
            ctrl_ok += 1
    ctrl_acc = ctrl_ok / max(len(ctrl_va), 1)

    def eval_domain(val_rows):
        exact, key_hit = 0, 0
        for row in val_rows:
            ai = row.index("a")
            gold = row[ai + 1:-1]  # strip trailing 'end'
            pred = model.complete_tokens(row[:ai + 1], w2i, vocab, max_new=36)
            if pred == gold:
                exact += 1
            # Key semantic diagnosis match (first 4 words = primary diagnosis)
            if pred[:4] == gold[:4]:
                key_hit += 1
        return exact / max(len(val_rows), 1), key_hit / max(len(val_rows), 1)

    co_exact, co_key = eval_domain(co_va)
    fut_exact, fut_key = eval_domain(fut_va)
    dom_acc = 0.5 * (co_key + fut_key)

    print(
        f"\nHOLDOUT VERIFICATION:\n"
        f"  Review Controller Unseen Acc : {ctrl_acc*100:.2f}% ({ctrl_ok}/{len(ctrl_va)})\n"
        f"  Company Analyst Unseen Acc   : exact={co_exact*100:.2f}% | diagnosis={co_key*100:.2f}% ({len(co_va)} unseen profiles)\n"
        f"  Futures Analyst Unseen Acc   : exact={fut_exact*100:.2f}% | diagnosis={fut_key*100:.2f}% ({len(fut_va)} unseen profiles)",
        flush=True,
    )

    # Sample live generations
    print("\nSAMPLE LIVE GENERATIONS:")
    for q in [
        "how do i analyze a company before buying its stock",
        "what is backwardation in futures",
        "how do i read open interest with price in futures",
        "how should i trade a small 100 to 500 dollar account",
    ]:
        ans = " ".join(model.complete_tokens(["q"] + tokenize_line(q) + ["a"], w2i, vocab, max_new=44))
        print(f"  Q: {q}\n  A: {ans}")

    # Export Rust-compatible TradeLm v4 JSON
    r = lambda t: [round(float(v), 5) for v in t.detach().cpu().numpy().ravel()]
    obj = {
        "vocab": vocab,
        "d_model": D,
        "ffn_dim": FFN,
        "ctx_len": CTX,
        "n_heads": N_HEADS,
        "use_residual": True,
        "use_rmsnorm": True,
        "use_squared_relu": True,
        "embed": r(model.embed),
        "pos_embed": r(model.pos_embed),
        "wq": r(model.wq),
        "wk": r(model.wk),
        "wv": r(model.wv),
        "w_att_out": r(model.w_att_out),
        "wff1": r(model.wff1),
        "bff1": r(model.bff1),
        "wff2": r(model.wff2),
        "bff2": r(model.bff2),
        "wo": r(model.wo),
        "bias": r(model.bias),
        "samples": len(train_pairs),
        "loss": round(float(last_loss), 5),
        "start_loss": round(float(start_loss), 5),
        "controller_accuracy": round(float(ctrl_acc), 5),
        "domain_accuracy": round(float(dom_acc), 5),
        "loops": LOOPS,
        "loop_emb": r(model.loop_emb),
        "w_seam": r(model.w_seam),
        "b_seam": r(model.b_seam),
        "engram_size": ENGRAM_SIZE,
        "engram_table": r(model.engram_table),
        "engram_gate_bias": round(float(model.engram_gate_bias.item()), 5),
        "engram_use_4gram": True,
        "lm_gdp": model.lm_gdp.export_rust_dict(),
        "early_exit_conf": 0.94,
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(obj))
    print(f"\nExported TradeLM v4 -> {OUT} ({OUT.stat().st_size / 1e6:.2f} MB, {n_params:,} params) in {time.time()-t0:.1f}s")

    # Export bit-exact Rust↔Python parity fixture
    parity_cases = []
    sample_prompts = [
        ["state", "sym", "xauusd", "stance", "leanbuy", "blocked", "no", "unseen", "calendar", "headlines", "act"],
        ["ctx", "company", "nvda", "growth", "high", "margins", "expanding", "balance", "netcash", "valuation", "fair", "guidance", "raised", "earnings", "clear", "q", "analyze", "company", "a"],
        ["ctx", "future", "gc", "curve", "backwardation", "oi", "rising", "price", "up", "cvd", "bullish", "roll", "active", "session", "rth", "q", "analyze", "future", "a"],
        ["q", "what", "is", "contango", "in", "futures", "a"],
    ]
    with torch.no_grad():
        for toks in sample_prompts:
            c = [w2i[w] for w in toks if w in w2i]
            L = len(c)
            z = model.forward_all_loops(
                torch.tensor([c]), torch.tensor([L]),
                torch.tensor([_engram_hash_py(c[-2:], 131, ENGRAM_SIZE)]),
                torch.tensor([_engram_hash_py(c[-3:], 257, ENGRAM_SIZE)]),
                torch.tensor([_engram_hash_py(c[-4:], 521, ENGRAM_SIZE)]),
                torch.tensor([L >= 3]), torch.tensor([L >= 4]),
            )[-1][0]
            p = F.softmax(z, dim=-1)
            idx = int(p.argmax().item())
            parity_cases.append({"tokens": toks, "expected_word": vocab[idx], "expected_prob": round(float(p[idx].item()), 6)})
    PARITY_OUT.write_text(json.dumps({"cases": parity_cases}, indent=2))
    print(f"Saved TradeLM v4 parity check -> {PARITY_OUT}")


if __name__ == "__main__":
    main()
