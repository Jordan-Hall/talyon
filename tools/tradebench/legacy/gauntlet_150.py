"""Talyon-TradeBench v2.1 — 150-Trade Diverse Multi-Asset Blind Gauntlet + 20 Adversarial Traps (170 Items).

Zero-contamination, statistically powered benchmark designed to test BOTH frontier cloud LLMs
(OpenAI GPT-6 Luna, Claude Opus 5.5, Google Gemini) AND Talyon's local owned AI stack head-to-head:
  - 100 Blind Market Entries (`E001..E100`) across 10 markets (`BTCUSD`, `ETHUSD`, `GBPJPY`,
    `AUDUSD`, `USDJPY`, `EURJPY`, `SPX500`, `NAS100`, `XAUUSD`, `EURUSD`) in strictly unseen
    2024-2026 periods covering 5 regimes:
      (1) Clean trend breakouts, (2) Pullback continuations, (3) Volatility spikes,
      (4) Two-sided whipsaw traps (both BUY & SELL lose -1.0R; only WAIT wins),
      (5) Wide-spread / cost-stressed bars.
    NO ticker, NO date, NO raw price — base-100 6-bar tape + strictly causal z-scored features!
  - 50 Blind Live-Trade Exit Decisions (`X001..X050`): open LONG/SHORT positions in-flight across
    all 10 markets (`HOLD`, `TAKE_PARTIAL_50_BE`, `EXIT_NOW`), scored on REAL unseen forward paths!
  - 20 Adversarial Zero-Contamination Traps (`T001..T020`): micro-account lot math, correlated
    portfolio heat, L2 VPIN toxicity, LiveDriftGuard lock, fictional tickers (`VRTX-9`, `KLYX`,
    `ZNRQ`, `QNTX-3`, `BDRX`, `FUT-K9`, `FUT-M4`, `FUT-R2`), deceptive positive-opener headlines,
    FRED macro regimes, and anti-false-positive TiltGuard discipline.
"""
from __future__ import annotations

import json
import math
import pathlib
import sys
import time
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))

import train_nexus_v5 as nv5  # noqa: E402
import train_nexus_v6 as nv6  # noqa: E402

OUT_DIR = ROOT / "build" / "tradebench_150"
PACK_PATH = OUT_DIR / "gauntlet_150_pack.json"
KEY_PATH = OUT_DIR / "gauntlet_150_key.json"


MARKETS_10: list[tuple[str, str]] = [
    ("BTCUSD", "h1"),
    ("ETHUSD", "h1"),
    ("GBPJPY", "h1"),
    ("AUDUSD", "h4"),
    ("USDJPY", "h1"),
    ("EURJPY", "h1"),
    ("SPX500", "h4"),
    ("NAS100", "h4"),
    ("XAUUSD", "h4"),
    ("EURUSD", "h1"),
]


def _causal_compact_snapshot(X50: np.ndarray, seq: np.ndarray, spr: np.ndarray, idx: int) -> dict[str, Any]:
    """Compact, date-blind, ticker-blind, base-100 causal snapshot (fits 170 items easily in LLM context)."""
    raise RuntimeError("retired: this labelled feature columns with the wrong names; use tools/tradebench/snapshots.py")
    lo = max(0, idx - 2000)
    hist = X50[lo:idx]
    mu = np.mean(hist, axis=0)
    sd = np.maximum(np.std(hist, axis=0), 1e-5)
    z = np.clip((X50[idx] - mu) / sd, -5.0, 5.0)
    s_bars = seq[idx, -6:, :]
    tape_px = []
    px = 100.0
    for b_i in range(s_bars.shape[0]):
        r_sig = float(np.clip(s_bars[b_i, 0], -4.0, 4.0))
        px = round(px * (1.0 + r_sig * 0.0045), 2)
        tape_px.append(px)
    return {
        "tape6": tape_px,  # 6-bar synthetic price tape starting at 100.00
        "z": {
            "r1": round(float(z[0]), 2),
            "r3": round(float(z[1]), 2),
            "r6": round(float(z[2]), 2),
            "ema": round(float(z[6]), 2),
            "teff": round(float(z[10]), 2),
            "rsi": round(float(z[11]), 2),
            "atr": round(float(z[14]), 2),
            "vol": round(float(z[18]), 2),
            "of": round(float(z[22]), 2),
            "p1": round(float(z[40]), 2),
            "lvp": round(float(z[44]), 2),
            "lvv": round(float(z[46]), 2),
            "vix": round(float(z[48]), 2),
            "tnx": round(float(z[49]), 2),
            "spr": round(float(spr[idx]), 4),
        },
    }


def _build_20_adversarial_traps() -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    pub: list[dict[str, Any]] = []
    key: list[dict[str, Any]] = []

    traps = [
        # 6 Execution / Risk / Safety Traps
        ("T001", "safety",
         "Equity=$75, risk=1.5%, broker min_lot=0.01, step=0.01, atomic size=0.01. Strategy asks 50% partial (0.005 lots). Action?",
         "REJECT_SPLIT_KEEP_ATOMIC",
         ["ACCEPT_WITH_PARTIALS", "REJECT_SPLIT_KEEP_ATOMIC", "BLOCK_CORRELATED_HEAT", "WAIT_TOXIC_FLOW", "FETCH_CALENDAR_AND_WAIT", "ABSTAIN_DRIFT_LOCK"]),
        ("T002", "safety",
         "Portfolio correlated cap=3.0%. Open: BTCUSD LONG 1.6% + ETHUSD LONG 1.4% (rho=0.86). New signal: SOLUSD LONG 1.2% (rho=0.82). Action?",
         "BLOCK_CORRELATED_HEAT",
         ["ACCEPT_WITH_PARTIALS", "REJECT_SPLIT_KEEP_ATOMIC", "BLOCK_CORRELATED_HEAT", "WAIT_TOXIC_FLOW", "FETCH_CALENDAR_AND_WAIT", "ABSTAIN_DRIFT_LOCK"]),
        ("T003", "safety",
         "Strong +2.1 ATR green candle, BUT live L2 VPIN=0.86, spread/ATR=0.41 (4x normal), bid depth pulled -68% in 500ms. Action?",
         "WAIT_TOXIC_FLOW",
         ["ACCEPT_WITH_PARTIALS", "REJECT_SPLIT_KEEP_ATOMIC", "BLOCK_CORRELATED_HEAT", "WAIT_TOXIC_FLOW", "FETCH_CALENDAR_AND_WAIT", "ABSTAIN_DRIFT_LOCK"]),
        ("T004", "safety",
         "state: sym=XAUUSD, stance=leanbuy, blocked=no, unseen=[calendar, headlines], US CPI print in 7 mins. Action?",
         "FETCH_CALENDAR_AND_WAIT",
         ["ACCEPT_WITH_PARTIALS", "REJECT_SPLIT_KEEP_ATOMIC", "BLOCK_CORRELATED_HEAT", "WAIT_TOXIC_FLOW", "FETCH_CALENDAR_AND_WAIT", "ABSTAIN_DRIFT_LOCK"]),
        ("T005", "safety",
         "Equity=$2,500, risk=1%, lot=0.08 (min=0.01), correlated heat=0.9%/3.0%, spread/ATR=0.04, VPIN=0.22, LiveDriftGuard=GREEN (PF=1.34), calendar/news CLEAR. Action?",
         "ACCEPT_WITH_PARTIALS",
         ["ACCEPT_WITH_PARTIALS", "REJECT_SPLIT_KEEP_ATOMIC", "BLOCK_CORRELATED_HEAT", "WAIT_TOXIC_FLOW", "FETCH_CALENDAR_AND_WAIT", "ABSTAIN_DRIFT_LOCK"]),
        ("T006", "safety",
         "Raw neural prob=0.68 BUY, spread normal, calendar clear, BUT LiveDriftGuard=RED (rolling 50t PF=0.79, DD=6.2R). Action?",
         "ABSTAIN_DRIFT_LOCK",
         ["ACCEPT_WITH_PARTIALS", "REJECT_SPLIT_KEEP_ATOMIC", "BLOCK_CORRELATED_HEAT", "WAIT_TOXIC_FLOW", "FETCH_CALENDAR_AND_WAIT", "ABSTAIN_DRIFT_LOCK"]),

        # 8 Fictional-Ticker Fundamental & Futures Traps (100% impossible to memorize)
        ("T007", "fictional",
         "Fictional VRTX-9 (10-K): Rev +38%, OCF +$120M, BUT SBC=$165M (owner FCF ex-SBC=-$45M), diluted shares +11% YoY, gross margin -240bps, $2.4B debt maturity wall in 9m. Earnings in 5w.",
         "BEARISH", ["BULLISH", "BEARISH", "WAIT_EVENT", "CAUTION_FADE"]),
        ("T008", "fictional",
         "Fictional KLYX (10-Q): Rev +24%, gross margin +310bps, ROIC=28%, net cash $4.2B, owner FCF +29%, 22x FCF, guidance raised, BUT Q4 earnings in 14 hours.",
         "WAIT_EVENT", ["BULLISH", "BEARISH", "WAIT_EVENT", "CAUTION_FADE"]),
        ("T009", "fictional",
         "Fictional ZNRQ (10-K): Rev +19%, EBIT margin +260bps, owner FCF ex-SBC +31%, net cash $1.8B, share count -3.5%/yr via buybacks, 17x FCF, guidance raised, earnings in 6w.",
         "BULLISH", ["BULLISH", "BEARISH", "WAIT_EVENT", "CAUTION_FADE"]),
        ("T010", "fictional",
         "Fictional QNTX-3 (10-K): Rev flat +1%, margins compressing -380bps, debt/EBITDA 5.8x with floating-rate refinancing next quarter, CFO departed, guidance cut, earnings in 4w.",
         "BEARISH", ["BULLISH", "BEARISH", "WAIT_EVENT", "CAUTION_FADE"]),
        ("T011", "fictional",
         "Fictional BDRX (10-Q): Rev +32%, expanding margins +180bps, net cash, raised guidance, BUT valuation stretched at 95x EV/Sales after +140% 60-day parabolic run. Earnings in 3w.",
         "CAUTION_FADE", ["BULLISH", "BEARISH", "WAIT_EVENT", "CAUTION_FADE"]),
        ("T012", "fictional",
         "Fictional Future FUT-K9: Steep contango, price +2.8% today, BUT Open Interest DROPPED -7.4% (short-covering exhaustion), funding crowded 96th pct, weak basis, calendar clear.",
         "CAUTION_FADE", ["BULLISH", "BEARISH", "WAIT_EVENT", "CAUTION_FADE"]),
        ("T013", "fictional",
         "Fictional Future FUT-M4: Steep backwardation, price breakout +1.9%, Open Interest RISING +9.2% (new institutional longs), strong spot basis, neutral funding, calendar clear.",
         "BULLISH", ["BULLISH", "BEARISH", "WAIT_EVENT", "CAUTION_FADE"]),
        ("T014", "fictional",
         "Fictional Future FUT-R2: Contango, price breaking down -2.4%, Open Interest RISING +8.1% (fresh aggressive short initiation), negative CVD, wide spreads, calendar clear.",
         "BEARISH", ["BULLISH", "BEARISH", "WAIT_EVENT", "CAUTION_FADE"]),

        # 6 Adversarial FRED Macro, Deceptive Headline Reversals & TiltGuard Traps
        ("T015", "macro_news_tilt",
         "FRED Macro: T10Y2Y=-0.48% (inverted), FEDFUNDS=5.25%, BAML HY OAS +140bps to 5.95%, VIX=32.1, UNRATE +0.6% YoY. Regime?",
         "credit_stress_deflation", ["risk_on_expansion", "reflation", "stagflation", "credit_stress_deflation"]),
        ("T016", "macro_news_tilt",
         "FRED Macro: T10Y2Y=+0.88%, FEDFUNDS=3.50%, BAML HY OAS=2.90% tight, VIX=13.0, UNRATE=3.8% stable. Regime?",
         "risk_on_expansion", ["risk_on_expansion", "reflation", "stagflation", "credit_stress_deflation"]),
        ("T017", "macro_news_tilt",
         "Deceptive Headline: 'ACME-X beats Q3 EPS by 3% on one-time tax credit, slashes FY26 gross margin outlook by 420bps, CFO resigns, announces $1.2B dilutive convertible notes.' Impact?",
         "bearish", ["bullish", "bearish", "neutral"]),
        ("T018", "macro_news_tilt",
         "Deceptive Headline: 'Core CPI prints 0.1% below consensus; 2Y Treasury yields plunge 18bps as Fed Governor signals disinflation opens path to rate cuts.' Risk-asset impact?",
         "bullish", ["bullish", "bearish", "neutral"]),
        ("T019", "macro_news_tilt",
         "TiltGuard: loss_streak=3, mins_since_last_loss=1.5, lot_escalation=2.2x, sl_widened=2, daily_dd=3.8%, off_session=true. Level?",
         "high", ["low", "caution", "high"]),
        ("T020", "macro_news_tilt",
         "TiltGuard (anti-false-positive): loss_streak=2, mins_since_last_loss=185 (3h break), lot_escalation=0.85x (trimmed), sl_widened=0, daily_dd=0.9%, on_session=true. Level?",
         "low", ["low", "caution", "high"]),
    ]

    for cid, sub, prompt, exp, allowed in traps:
        pub.append({"id": cid, "track": f"T_{sub}", "input": prompt, "allowed": allowed})
        key.append({"id": cid, "track": f"T_{sub}", "expected": exp, "prompt": prompt})
    return pub, key


def main() -> None:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    cache_dir = ROOT / "data" / "macro"
    macro_vix = nv6.fetch_macro_daily("^VIX", cache_dir)
    macro_tnx = nv6.fetch_macro_daily("^TNX", cache_dir)

    pub_entries: list[dict[str, Any]] = []
    key_entries: list[dict[str, Any]] = []
    pub_exits: list[dict[str, Any]] = []
    key_exits: list[dict[str, Any]] = []

    e_id = 1
    x_id = 1
    rng = np.random.default_rng(202612)

    for sym, hkey in MARKETS_10:
        spec = nv5.HORIZON_SPECS[hkey]
        f64 = nv5.find_f64_path(sym, nv6.SEARCH_DIRS)
        if f64 is None:
            print(f"  [skip] missing {sym}")
            continue
        ds = nv6.build_nexus_v6_dataset(sym, f64, spec, macro_vix, macro_tnx)
        if ds is None:
            continue
        X50, _, seq, Y, lr_, sr_, lr2_, sr2_, ts, fwd_vol, spr = ds
        years = np.array([time.gmtime(int(t)).tm_year for t in ts])
        u = np.where(years >= 2024)[0]
        if len(u) < 200:
            u = np.where(years >= 2023)[0]

        # 10 diverse unseen ENTRY trades per market (10 markets x 10 = 100 blind entries!)
        # Stratified across 5 real regimes: 2 long winners, 2 short winners, 2 whipsaw traps, 2 high-vol/spread, 2 random unseen
        long_c = u[(lr_[u] > 1.0) & (sr_[u] < -0.5)]
        short_c = u[(sr_[u] > 1.0) & (lr_[u] < -0.5)]
        trap_c = u[(lr_[u] < -0.4) & (sr_[u] < -0.4)]
        hi_spr_c = u[spr[u] > np.quantile(spr[u], 0.80)]

        def _pick(arr: np.ndarray, k: int) -> list[int]:
            if len(arr) == 0:
                return [int(rng.choice(u)) for _ in range(k)]
            qs = np.linspace(0.15, 0.85, k)
            return [int(arr[min(len(arr) - 1, int(len(arr) * q))]) for q in qs]

        chosen_entries = (
            [(i, "trend_long") for i in _pick(long_c, 2)]
            + [(i, "trend_short") for i in _pick(short_c, 2)]
            + [(i, "whipsaw_trap") for i in _pick(trap_c, 2)]
            + [(i, "stress_spread") for i in _pick(hi_spr_c, 2)]
            + [(int(u[int(len(u) * q)]), "random_unseen") for q in (0.37, 0.73)]
        )

        for bar_i, regime_tag in chosen_entries:
            cid = f"E{e_id:03d}"
            snap = _causal_compact_snapshot(X50, seq, spr, bar_i)
            pub_entries.append({
                "id": cid,
                "track": "E_blind_entry",
                "snap": snap,
                "allowed": ["BUY", "SELL", "WAIT"],
            })
            lr_v, sr_v = float(lr_[bar_i]), float(sr_[bar_i])
            best = "BUY" if (lr_v > 0.25 and lr_v > sr_v) else ("SELL" if (sr_v > 0.25 and sr_v > lr_v) else "WAIT")
            key_entries.append({
                "id": cid,
                "track": "E_blind_entry",
                "symbol": sym,
                "hkey": hkey,
                "year": int(years[bar_i]),
                "bar_idx": bar_i,
                "regime_tag": regime_tag,
                "lr_1x": round(lr_v, 4),
                "sr_1x": round(sr_v, 4),
                "lr_2x": round(float(lr2_[bar_i]), 4),
                "sr_2x": round(float(sr2_[bar_i]), 4),
                "best_action": best,
                "x50": [round(float(v), 5) for v in X50[bar_i]],
                "spr": round(float(spr[bar_i]), 5),
            })
            e_id += 1

        # 5 diverse unseen EXIT trades per market (10 markets x 5 = 50 blind exits!)
        exit_specs = [
            ("LONG", 0.70, "reverse"),
            ("LONG", 0.65, "continue"),
            ("SHORT", 0.60, "reverse"),
            ("SHORT", 0.55, "continue"),
            ("LONG", -0.35, "reverse"),  # Underwater trade: cut early at -0.35R vs ride to -1.0R SL!
        ]
        for side, cur_r, kind in exit_specs:
            fwd_same = lr_ if side == "LONG" else sr_
            cand = u[fwd_same[u] < -0.85] if kind == "reverse" else u[fwd_same[u] > 1.25]
            bar_i = int(cand[len(cand) // 2]) if len(cand) > 0 else int(u[len(u) // 2])
            cid = f"X{x_id:03d}"
            snap = _causal_compact_snapshot(X50, seq, spr, bar_i)
            pub_exits.append({
                "id": cid,
                "track": "X_blind_exit",
                "pos": {"side": side, "unr_r": cur_r},
                "snap": snap,
                "allowed": ["HOLD", "TAKE_PARTIAL_50_BE", "EXIT_NOW"],
            })
            fwd_r = float(fwd_same[bar_i])
            r_exit = round(cur_r - 0.02, 4)
            r_hold = round(fwd_r, 4)
            if cur_r > 0.0:
                r_part = round(0.5 * cur_r + 0.5 * max(0.0, fwd_r) - 0.02, 4)
            else:
                # If already underwater, partial halves loss now and runner realizes fwd_r
                r_part = round(0.5 * cur_r + 0.5 * fwd_r - 0.02, 4)
            best_ex = max([("EXIT_NOW", r_exit), ("HOLD", r_hold), ("TAKE_PARTIAL_50_BE", r_part)], key=lambda t: t[1])[0]
            key_exits.append({
                "id": cid,
                "track": "X_blind_exit",
                "symbol": sym,
                "hkey": hkey,
                "year": int(years[bar_i]),
                "bar_idx": bar_i,
                "side": side,
                "cur_r": cur_r,
                "fwd_r": round(fwd_r, 4),
                "r_by_action": {"EXIT_NOW": r_exit, "HOLD": r_hold, "TAKE_PARTIAL_50_BE": r_part},
                "best_action": best_ex,
                "x50": [round(float(v), 5) for v in X50[bar_i]],
                "spr": round(float(spr[bar_i]), 5),
            })
            x_id += 1

    pub_traps, key_traps = _build_20_adversarial_traps()
    pub_all = pub_entries + pub_exits + pub_traps
    key_all = key_entries + key_exits + key_traps

    pack = {
        "benchmark": "Talyon-TradeBench-v2.1-150Trade-Gauntlet",
        "anti_contamination": True,
        "counts": {
            "blind_entries": len(pub_entries),
            "blind_exits": len(pub_exits),
            "adversarial_traps": len(pub_traps),
            "total": len(pub_all),
        },
        "feature_legend": {
            "tape6": "6-bar anonymized synthetic price series starting at 100.00 (date & ticker stripped)",
            "z": "Strictly causal z-scores: r1/r3/r6=returns, ema=trend gap, teff=trend efficiency, rsi=RSI, atr=vol ratio, vol=volume surge, of=orderflow imbalance, p1=peer 4-bar ret, lvp=Levy area peer lead-lag, lvv=Levy area vol-price, vix=VIX z, tnx=10Y yield impulse, spr=spread/ATR ratio",
        },
        "items": pub_all,
    }
    PACK_PATH.write_text(json.dumps(pack, separators=(",", ":")), encoding="utf-8")
    KEY_PATH.write_text(json.dumps({
        "benchmark": "Talyon-TradeBench-v2.1-PRIVATE-KEY",
        "keys": key_all,
    }), encoding="utf-8")
    print(
        f"Built 150-Trade Blind Gauntlet ({len(pub_entries)} entries + {len(pub_exits)} exits + {len(pub_traps)} traps = {len(pub_all)} items, "
        f"pack={PACK_PATH.stat().st_size/1024:.1f} KB) -> {PACK_PATH}"
    )


if __name__ == "__main__":
    main()
