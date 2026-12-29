#!/usr/bin/env python3
"""Single Canonical Broker Contract & Cost Specification Shared Across ALL TradeBench Tracks.

Resolves Cross-Lab Audit P0-4 & P1-4:
  - One single source of truth for contract size, empirical raw/P90/retail spreads, commissions,
    overnight swaps (strictly positive retail CFD financing cost on BOTH legs — never inverted to a
    free rebate under stress!), ESMA leverage caps, and realistic ATR-derived minimum-lot stop USD
    (e.g. XAUUSD 0.01 lot = 1 oz -> ~$25 H4 stop, NOT physically impossible $2.60!).
  - Exact horizon hold duration matching each track's real simulation horizon (`16h` H1, `48h` H4 SPX500).
  - Exact embedded spread tracking so Track 6 NEVER double-counts or under-counts raw crypto spreads.
"""
from __future__ import annotations

from typing import Any

# Retail leverage caps (ESMA/FCA): 30:1 only for pairs of USD, EUR, JPY, GBP, CAD and CHF; 20:1 for other pairs, gold
# and major indices; 2:1 for crypto. AUDUSD is therefore 20:1 while EURJPY and GBPJPY are 30:1.
# Canonical empirical broker specifications (retail CFD / Raw ECN industry standards)
# `key_embedded_bps`: spread already deducted inside pre-built Track 3/4/6 private keys (`nv5` used 2.0 bps crypto, ~0.8 bps FX/index)
BROKER_SPECS: dict[str, dict[str, Any]] = {
    "EURUSD": {
        "raw_bps": 0.26, "p90_bps": 0.53, "std_markup_bps": 0.85, "key_embedded_bps": 0.26,
        "rt_comm_per_minlot": 0.07, "swap_l_bps": 1.6, "swap_s_bps": 0.6,
        "min_lot_notional": 1080.0, "esma_lev": 30.0, "std_lev": 30.0,
        "min_sl_usd": 3.20, "asset": "fx", "hold_sec": 16 * 3600,
    },
    "USDJPY": {
        "raw_bps": 0.32, "p90_bps": 0.58, "std_markup_bps": 0.90, "key_embedded_bps": 0.32,
        "rt_comm_per_minlot": 0.07, "swap_l_bps": 0.5, "swap_s_bps": 2.2,
        "min_lot_notional": 1000.0, "esma_lev": 30.0, "std_lev": 30.0,
        "min_sl_usd": 3.50, "asset": "fx", "hold_sec": 16 * 3600,
    },
    "GBPUSD": {
        "raw_bps": 0.60, "p90_bps": 0.75, "std_markup_bps": 1.00, "key_embedded_bps": 0.60,
        "rt_comm_per_minlot": 0.07, "swap_l_bps": 1.2, "swap_s_bps": 1.1,
        "min_lot_notional": 1270.0, "esma_lev": 30.0, "std_lev": 30.0,
        "min_sl_usd": 4.20, "asset": "fx", "hold_sec": 16 * 3600,
    },
    "AUDUSD": {
        "raw_bps": 1.36, "p90_bps": 1.66, "std_markup_bps": 1.10, "key_embedded_bps": 1.36,
        "rt_comm_per_minlot": 0.07, "swap_l_bps": 1.4, "swap_s_bps": 0.9,
        "min_lot_notional": 660.0, "esma_lev": 20.0, "std_lev": 20.0,
        "min_sl_usd": 2.80, "asset": "fx", "hold_sec": 16 * 3600,
    },
    "USDCAD": {
        "raw_bps": 0.87, "p90_bps": 1.16, "std_markup_bps": 1.10, "key_embedded_bps": 0.87,
        "rt_comm_per_minlot": 0.07, "swap_l_bps": 0.7, "swap_s_bps": 1.6,
        "min_lot_notional": 1000.0, "esma_lev": 30.0, "std_lev": 30.0,
        "min_sl_usd": 3.10, "asset": "fx", "hold_sec": 16 * 3600,
    },
    "EURJPY": {
        "raw_bps": 0.58, "p90_bps": 0.87, "std_markup_bps": 1.20, "key_embedded_bps": 0.58,
        "rt_comm_per_minlot": 0.07, "swap_l_bps": 0.6, "swap_s_bps": 2.1,
        "min_lot_notional": 1080.0, "esma_lev": 30.0, "std_lev": 30.0,
        "min_sl_usd": 4.10, "asset": "fx", "hold_sec": 16 * 3600,
    },
    "GBPJPY": {
        "raw_bps": 0.95, "p90_bps": 1.36, "std_markup_bps": 1.40, "key_embedded_bps": 0.95,
        "rt_comm_per_minlot": 0.07, "swap_l_bps": 0.7, "swap_s_bps": 2.4,
        "min_lot_notional": 1270.0, "esma_lev": 30.0, "std_lev": 30.0,
        "min_sl_usd": 5.20, "asset": "fx", "hold_sec": 16 * 3600,
    },
    # 0.01 lot XAUUSD = 1 troy oz (~$2,650 notional); realistic H4 1.5x ATR stop is ~$25/oz!
    "XAUUSD": {
        "raw_bps": 0.54, "p90_bps": 0.69, "std_markup_bps": 0.95, "key_embedded_bps": 0.54,
        "rt_comm_per_minlot": 0.07, "swap_l_bps": 1.9, "swap_s_bps": 0.8,
        "min_lot_notional": 2650.0, "esma_lev": 20.0, "std_lev": 20.0,
        "min_sl_usd": 25.00, "asset": "metal", "hold_sec": 48 * 3600,
    },
    # H4 SPX500 (12 x H4 = 48h horizon, ~$590 mini-CFD notional, ~0.85% H4 stop = ~$5.00)
    "SPX500": {
        "raw_bps": 0.59, "p90_bps": 0.59, "std_markup_bps": 1.20, "key_embedded_bps": 0.59,
        "rt_comm_per_minlot": 0.05, "swap_l_bps": 2.1, "swap_s_bps": 0.9,
        "min_lot_notional": 590.0, "esma_lev": 20.0, "std_lev": 20.0,
        "min_sl_usd": 5.00, "asset": "index", "hold_sec": 48 * 3600,
    },
    "NAS100": {
        "raw_bps": 0.32, "p90_bps": 0.37, "std_markup_bps": 1.00, "key_embedded_bps": 0.32,
        "rt_comm_per_minlot": 0.05, "swap_l_bps": 2.1, "swap_s_bps": 0.9,
        "min_lot_notional": 2100.0, "esma_lev": 20.0, "std_lev": 20.0,
        "min_sl_usd": 18.00, "asset": "index", "hold_sec": 48 * 3600,
    },
    "GER40": {
        "raw_bps": 0.68, "p90_bps": 1.24, "std_markup_bps": 1.20, "key_embedded_bps": 0.68,
        "rt_comm_per_minlot": 0.05, "swap_l_bps": 1.8, "swap_s_bps": 0.8,
        "min_lot_notional": 2050.0, "esma_lev": 20.0, "std_lev": 20.0,
        "min_sl_usd": 16.00, "asset": "index", "hold_sec": 48 * 3600,
    },
    # Crypto CFD: nv5 embedded ONLY 2.0 bps RT; real raw spread is 9.55 / 6.50 bps, and retail CFD swaps
    # are positive financing cost on BOTH legs (NEVER a negative rebate doubled under stress!)
    "BTCUSD": {
        "raw_bps": 9.55, "p90_bps": 9.55, "std_markup_bps": 15.0, "key_embedded_bps": 2.00,
        "rt_comm_per_minlot": 0.76, "swap_l_bps": 2.5, "swap_s_bps": 1.5,
        "min_lot_notional": 950.0, "esma_lev": 2.0, "std_lev": 10.0,
        "min_sl_usd": 14.00, "asset": "crypto", "hold_sec": 16 * 3600,
    },
    "ETHUSD": {
        "raw_bps": 6.50, "p90_bps": 8.50, "std_markup_bps": 15.0, "key_embedded_bps": 2.00,
        "rt_comm_per_minlot": 0.27, "swap_l_bps": 2.5, "swap_s_bps": 1.5,
        "min_lot_notional": 340.0, "esma_lev": 2.0, "std_lev": 10.0,
        "min_sl_usd": 6.50, "asset": "crypto", "hold_sec": 16 * 3600,
    },
}


TIERS: list[dict[str, Any]] = [
    {"id": "micro_100", "label": "$100 Micro", "start_usd": 100.0, "risk_pct": 0.015, "max_minlot_risk_pct": 0.035},
    {"id": "small_500", "label": "$500 Small", "start_usd": 500.0, "risk_pct": 0.0125, "max_minlot_risk_pct": 0.025},
    {"id": "std_5000", "label": "$5,000 Std", "start_usd": 5000.0, "risk_pct": 0.010, "max_minlot_risk_pct": 0.020},
    {"id": "desk_10000", "label": "$10,000 Desk", "start_usd": 10000.0, "risk_pct": 0.010, "max_minlot_risk_pct": 0.015},
]


def get_spec(sym: str) -> dict[str, Any]:
    """Return canonical broker contract & cost spec for `sym` (falls back to EURUSD)."""
    return BROKER_SPECS.get(str(sym).upper(), BROKER_SPECS["EURUSD"])


def canonical_ema20_action(snap: dict[str, Any]) -> str:
    """Identical ungated EMA-20 Trend baseline across Tracks 2, 3, 4 & 6 (zero cross-track rule drift!)."""
    z = snap.get("z", {})
    ema = float(z.get("ema", 0.0))
    return "BUY" if ema > 0.35 else ("SELL" if ema < -0.35 else "WAIT")


def canonical_rsi14_action(snap: dict[str, Any]) -> str:
    """Identical ungated RSI-14 Mean-Reversion baseline across Tracks 2, 3, 4 & 6.
    Note: Track 2 uses normalized [-1, +1] rsi_c (`|rsi| <= 1.0`) while Track 3/4 use z-scored rsi (`std ~ 1.0`);
    we check `rsi_scale` cleanly using 0.70 z-score (or 0.45 for bounded [-1, +1] Track 2 `rsi_c`)."""
    z = snap.get("z", {})
    rsi = float(z.get("rsi", 0.0))
    # Track 2 snap has explicit `r12` & `clv` (bounded [-1,+1] rsi_c where 0.45 ~ 72.5/27.5 RSI!)
    thr = 0.45 if ("r12" in z and "clv" in z) else 0.70
    return "BUY" if rsi < -thr else ("SELL" if rsi > thr else "WAIT")


def classify_asset_class(sym: str) -> str:
    """Accurate asset-class classifier (fixes WTI->commodity, NSXUSD->index)."""
    s = sym.upper()
    if any(k in s for k in ("BTC", "ETH", "SOL", "XRP", "LINK", "BNB", "AVAX")):
        return "crypto"
    if any(k in s for k in ("XAU", "XAG", "PAXG")):
        return "metal"
    if any(k in s for k in ("WTI", "BRENT", "NGAS", "USO", "CL")):
        return "commodity"
    if any(k in s for k in ("SPX", "NAS", "NSX", "GER", "GRX", "UKX", "US30", "DAX", "FTSE", "NDX")):
        return "index"
    return "fx"


# Declared 2026 token pricing ($/1M in, $/1M out, $/1M cached-in) — 100% transparent & symmetric!
MODEL_TOKEN_PRICING: dict[str, tuple[float, float, float]] = {
    "talyon_edge_local": (0.0, 0.0, 0.0),
    "talyon_hosted_stack": (0.05, 0.15, 0.015),  # Includes real TradeLM hosted KV-cache + prefill cost!
    "qwen3_local": (0.0, 0.0, 0.0),
    "gemini_4_hydrogen": (0.15, 0.60, 0.015),    # Declared $0.15 / $0.60 / 1M
    "gemini_helium": (0.30, 2.50, 0.03),         # Declared $0.30 / $2.50 / 1M
    "gemini_orch": (1.25, 10.00, 0.125),         # Declared $1.25 / $10 / 1M
    "gemini_4_carbon": (1.25, 10.00, 0.125),     # Declared $1.25 / $10 / 1M (exact response header!)
    "gemini_4_neon": (1.25, 10.00, 0.125),       # Declared $1.25 / $10 / 1M
    "deepseek_flash": (0.15, 0.60, 0.003),
    "gpt_4o_mini": (0.15, 0.60, 0.075),
    "claude_opus": (4.00, 20.00, 0.20),
    "claude_sonnet": (2.00, 10.00, 0.10),
    "claude_haiku": (0.10, 0.50, 0.01),
}


def estimate_api_cost_usd(
    model_name: str,
    family: str = "cloud_llm",
    n_calls: int = 1,
    use_prompt_cache: bool = True,
    batch_symbols: int = 1,
    talyon_hosted: bool = False,
    mode: str | None = None,
) -> float:
    """Honest, exact API cost for `n_calls` bar evaluations (350 static system + 100 fresh bar in, 40 out).
    When `batch_symbols > 1` (e.g. 10 synchronized symbols per prompt), static system tokens amortize by `batch_symbols`!"""
    if mode == "uncached":
        use_prompt_cache = False
    elif mode == "cached":
        use_prompt_cache = True
    elif mode == "batched10":
        use_prompt_cache = True
        batch_symbols = 10
    low = model_name.lower()
    if family in ("baseline", "naive_baseline", "ta_baseline", "local_llm", "talyon_edge") or any(
        tok in low for tok in ("local", "qwen", "baseline", "always_", "ema", "rsi")
    ):
        return 0.0
    if family == "talyon_stack" or "talyon" in low:
        if not talyon_hosted:
            return 0.0
        in_p, out_p, cache_p = MODEL_TOKEN_PRICING["talyon_hosted_stack"]
    elif "hydrogen" in low:
        in_p, out_p, cache_p = MODEL_TOKEN_PRICING["gemini_4_hydrogen"]
    elif "helium" in low:
        in_p, out_p, cache_p = MODEL_TOKEN_PRICING["gemini_helium"]
    elif "orchestrator" in low or "orch" in low:
        in_p, out_p, cache_p = MODEL_TOKEN_PRICING["gemini_orch"]
    elif "carbon" in low:
        in_p, out_p, cache_p = MODEL_TOKEN_PRICING["gemini_4_carbon"]
    elif "neon" in low:
        in_p, out_p, cache_p = MODEL_TOKEN_PRICING["gemini_4_neon"]
    elif "deepseek" in low:
        in_p, out_p, cache_p = MODEL_TOKEN_PRICING["deepseek_flash"]
    elif "gpt" in low or "4o" in low:
        in_p, out_p, cache_p = MODEL_TOKEN_PRICING["gpt_4o_mini"]
    elif "sonnet" in low:
        in_p, out_p, cache_p = MODEL_TOKEN_PRICING["claude_sonnet"]
    elif "opus" in low:
        in_p, out_p, cache_p = MODEL_TOKEN_PRICING["claude_opus"]
    elif "haiku" in low:
        in_p, out_p, cache_p = MODEL_TOKEN_PRICING["claude_haiku"]
    else:
        in_p, out_p, cache_p = (0.50, 3.00, 0.05)

    sys_tok = 350.0 / max(1, batch_symbols)
    fresh_tok = 100.0
    out_tok = 40.0
    eff_sys_p = cache_p if use_prompt_cache else in_p
    per_call = (sys_tok * eff_sys_p + fresh_tok * in_p + out_tok * out_p) / 1_000_000.0
    return round(per_call * max(0, int(n_calls)), 4)
