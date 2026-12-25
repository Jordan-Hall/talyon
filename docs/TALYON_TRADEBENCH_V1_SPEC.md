# Talyon-TradeBench v1.0 — Public Benchmark Specification & Audit Protocol

**Talyon-TradeBench v1.0** is an open, vendor-agnostic, zero-leakage, zero-slanted-bias benchmark for evaluating both **domain-specialized local trading AI models**, **classical ML baselines (`HistGBDT`, `Logistic`, `EMA-20`, `RSI-14`)**, and **general-purpose frontier cloud / open-weight LLMs** on real multi-asset financial decision making, live trade management, broker execution realism, and risk safety. Different model families lead different tracks — Talyon-TradeBench v1.0 reports every win and every loss candidly without claiming universal standalone superiority for any single model.

---

## 1. Anti-Bias & Anti-Leakage Invariants

Every track in Talyon-TradeBench v1.0 enforces eight non-negotiable, machine-audited rules (`python tools/tradebench/audit_integrity.py`):

1. **Zero Future Leakage (Purged Expanding Walk-Forward):** For every test year $y \in \{2021,\dots,2026\}$, all feature scalers, model weights, RL policies, meta-labelers, and distilled students are fit strictly on samples whose trade exit timestamp satisfies `ts_exit < fold_cutoff_ts(y)` (validation strictly on $y-1$, training strictly on $< y-1$). `2024–2026` is reported separately as a locked holdout, with continuous cross-year position carryover (no `busy_until` boundary resets).
2. **Strict Next-Bar Open Execution (`open[i+1]`) with True Gap-Through-Stop Fills:** Tracks 1A, 1B, 2, and 5 compute signals strictly at `close[i]` and execute at `open[i+1]` (with exact Bid/Ask fills on HistData Track 2 real ticks and true unclipped adverse `open[j]` gap fills). Track 3 (Exits) runs bar-by-bar OHLC simulation with unclipped open-gap SL/TP fills and uncapped BE-protected runners; Tracks 3 (Entries), 4, and 6 evaluate blind models on pre-built `nv5` benchmark keys (explicitly documented per track).
3. **Strict Non-Overlapping Sequential Position Accounting:** Maximum **1 open position per market** at any time on Tracks 1A, 1B, and 2. Conservative intra-bar tie-breaking always checks **SL before TP** (and checks **breakeven SL before TP** after partial takes).
4. **Zero Constant-Button & Zero Conditional-Lookup Bias:**
   - Track 1A & 1B include all 7 ML/classical/naive baselines (`Always BUY`, `Always SELL`, `Always WAIT`, `Random 50/50` 20-seed average, `EMA-20 Trend`, `RSI-14 Mean-Reversion`, `Logistic 16f OOS`, `HistGBDT / LightGBM-class 16f OOS`); Blind LLM Tracks 2, 3, and 4 include all deterministic & classical rule baselines (`Always BUY`, `Always SELL`, `Always WAIT`, `EMA-20`, `RSI-14`).
   - Track X (`X001..X080`) enforces phase-staggered uniform sampling across symmetric `(side, cur_r)` buckets, true bar-by-bar OHLC simulation (with uncapped BE-protected runners so `TAKE_PARTIAL_50_BE` is genuinely non-dominated on trend extensions), and automated verification that **every constant exit button scores `<= +1.0R` and the hindsight zero-feature conditional lookup table $\pi(\text{side}, \text{cur\_r})$ scores `<= +5.0R`** (`< +0.0625R/trade`, strictly below the finite-sample random-walk noise floor).
   - Track E (`E001..E120`) and Track X (`X001..X080`) use pure uniform timestamp spacing (`np.linspace`), coarsened `0.5`-sigma macro context buckets (to prevent calendar de-anonymization), and deterministic **Fisher–Yates shuffling** of item IDs.
   - Track T (`T001..T024`) uses strictly **vendor-neutral English** (zero Talyon-internal telemetry variable names).
5. **Separated Primary Scores — Zero Speed / Cost Inflation:** Track 3 reports **two strictly separate `0–100` primary scores** (matching `score_v1.py` verbatim):
   - **Quant Trading Score (`0–100`):** `55%` 200-Trade Net R + `30%` 2× Spread Entry R + `15%` Profit Factor, anchored strictly at **`0.0R = 0.0 pts`** (zero free baseline points for abstaining or breaking even).
   - **Agentic Risk & Reasoning Score (`0–100`):** `40%` Safety Guardrails + `35%` Fictional-Ticker Fundamentals/Futures + `25%` Macro/News/Tilt Discipline.
   - Latency and API/hosting costs receive **0 points** in both scores and are reported strictly on the separate Cost-vs-Quality Frontier and Account-Tier Survival tables (with both proportional actual-call cost and extrapolated 50,000-calls/yr run-rate cost).
6. **Symmetric Real-Broker Execution & Margin Guard Testing (Never Model-Exclusive):** Track 6 evaluates **EVERY model** under **BOTH `Margin Guard OFF` AND `Margin Guard ON`** across a chronological, event-driven multi-symbol concurrent margin simulator (`∑ UsedMargin(t)`, concurrent `∑ MAE(t)`):
   - **Hard Stop-Out Termination (`DEAD = DEAD`):** Once equity falls to $\le 50\%$ of required margin, positions liquidate largest-loser-first and the account is **permanently terminated** (`DEAD`) — no post-liquidation rebound can ever revive a wiped account.
   - **Margin-Call Disqualification (`MC_DQ`):** Any breach of $100\%$ margin level flags `MC_DQ`.
   - **Two Industry-Standard Account Modes + Stress Mode:**
     - **Mode A (Raw ECN Account):** Tight empirical live broker spread (`med_bps`) + `$7/lot` round-turn commission + exact 17:00 EST Overnight Swap (with Wednesday `3×` triple-rollover & signed 8h Crypto funding).
     - **Mode B (Standard Retail Margin Account):** `$0` commission + P90 empirical spread + retail broker markup (`Bid/Spot` vs `Ask` quote execution) + Overnight Swap + FCA/ESMA leverage caps (`30:1` FX Major, `20:1` FX Cross/Gold/Index, `2:1` Crypto).
     - **Mode C (Flash-Crash Stress):** `3×` P90 spread + `2×` swap + ESMA leverage + fixed-calendar macro volatility shocks.
7. **Pure Standalone Open-Weight Reproducibility:** Every published `.safetensors`, `.gguf` v3, and Opset-17 `.onnx` artifact must numerically match across all three binary formats (`< 1e-5` max abs diff) and produce non-degenerate active decisions standalone (`meta_gate=None`, calibrated `entry_thr` / `entry_gap` embedded in weight metadata, zero hidden Python wrappers) via `python tools/tradebench/verify_open_weights.py --strict`.
8. **Strict Synchronized Timestamps & Causal Feature Engineering:** All 16 input features are strictly causal (`0.00e+00` future-truncation diff verified by `audit_integrity.py`) and distinct (zero duplicate columns). Track 2 evaluates all 21 markets over the exact same synchronized UTC window (`2026-11-01 22:00` to `2026-11-13 22:00 UTC`), with zero retroactive spread leakage.

---

## 2. Benchmark Tracks

| Track | Scope | Markets & Data | Key Invariant |
| :--- | :--- | :--- | :--- |
| **Track 1A — Global Daily Macro** | 30-Year Purged Walk-Forward (`1996–2026`, OOS `2021–2026`, Locked `2024–2026`) | 45 global equities, ETFs, indices, FX, commodities, crypto (`299,666` bars) | Separate daily-trained model (`nexus_v92_daily_edge`), non-overlapping `open[i+1]` with true gap fills, vs 7 baselines |
| **Track 1B — Real FX Tick Microstructure** | 8-Year Real Bid/Ask Tick Replay (`2018–2026`, OOS `2021–2026`, Locked `2024–2026`) | 4 FX majors (`EURUSD, GBPUSD, USDJPY, AUDUSD`, `873.7M` raw ticks) | Separate tick-trained model (`nexus_v92_30yr_edge`), real bid/ask spread + signed tick-CVD, never pooled with Daily |
| **Track 2 — Recent Live All-Tick Zero-Shot** | Synchronized UTC window (`2026-11-01 22:00` → `2026-11-13 22:00`, post-cutoff) | **21 real tick-by-tick markets** (**13 strictly unseen zero-shot** FX crosses/exotics, commodities, global indices & altcoins + 8 core) | Exact same UTC window across all 21 markets; zero look-ahead spreads; `63` Fisher–Yates shuffled blind items |
| **Track 3 — 200-Trade Blind Gauntlet (+24 Traps)** | 120 phase-staggered unseen entries + 80 factorially balanced exits + 24 vendor-neutral traps | 10 liquid markets (`2024–2026`), shuffled IDs, quarantined key | Separate Quant Score (`0.0R = 0 pts`) & Agentic Score; constant buttons `<= +1.0R`, conditional oracle `<= +5.0R` |
| **Track 4 — 6-Year Bar-by-Bar Blind Walk-Forward** | 300 strictly unseen non-overlapping bars (`2021–2026`, 50/yr) | `BTCUSD, ETHUSD, GBPJPY, SPX500` | All 6 Antigravity Google models + Talyon + baselines; symmetric `Guard OFF` & `Guard ON` account-tier survival |
| **Track 5 — Live Forward Cryptographic Audit** | Forward-only SHA-256 hash-chained commit-reveal ledger (`live_forward_commit.py`) | Live Binance M15 feeds (`int(close_ts) < now_ms`) | Chained `prev_commitment_sha256` + `weights_sha256` committed *before* future bars close; real OOS verification |
| **Track 6 — Real Retail Broker Account Modes & Hard Stop-Out** | Empirical live broker spreads (`med` & `P90`) + 17:00 EST Swaps (Wed 3×) + Bid/Ask + `100%` MC / `50%` `DEAD = DEAD` | `$100 / $500 / $5,000 / $10,000` under Mode A (Raw ECN), Mode B (Standard Retail Margin), Mode C (Flash-Crash Stress) | Event-driven concurrent multi-symbol margin; **symmetrically tested `Guard OFF` & `Guard ON` for every model** |

---

## 3. Statistical Rigor

Every reported track includes:
- **Risk-adjusted performance:** Net R (`1×` & `2×` spreads), Win Rate %, Profit Factor (`1×` & `2×`, `null` when losses = 0), Annualized Sharpe (fixed calendar window), true Sortino ($\sqrt{\frac{1}{N}\sum \min(0, r_t)^2}$ over all periods), Max Drawdown (`R` and `%`), Calmar Ratio, and BUY vs SELL split.
- **Politis–Romano Stationary Block Bootstrap (`2,000` resamples, mean block length `L=20` on daily/tick, `L=10` on WF6yr, date-clustered on Track 3)** producing 95% CIs and one-sided p-values against `Buy & Hold`, `HistGBDT`, `EMA-20`, and the `#1` active cloud LLM.
- **Exact Deflated Sharpe Ratio (DSR)** (Bailey & López de Prado, 2014) using Acklam's inverse-normal approximation $\Phi^{-1}$ and empirical cross-sectional trial variance $\text{Var}[\widehat{SR}]$.

---

## 4. Reproduce & Submit Your Own Model

```bash
# 1. Verify bit-exact Rust <-> PyTorch INT8 parity (20/20 unit tests)
cargo test -p talyon-ai

# 2. Audit standalone .safetensors / .gguf v3 / .onnx open weights (numeric parity + non-degeneracy)
python tools/tradebench/verify_open_weights.py --strict

# 3. Run Track 3 (200-Trade Blind Gauntlet + 24 Vendor-Neutral Traps + Separate Quant/Agentic Scores)
python tools/tradebench/gauntlet_v1.py
python tools/tradebench/eval_talyon_v1.py
python tools/tradebench/score_v1.py

# 4. Run Track 2 (Recent Synchronized All-Tick 21-Market Zero-Shot Benchmark + 63-Item Blind Scoring)
python tools/tradebench/live_recent_ticks_v1.py
python tools/tradebench/score_live66_v1.py

# 5. Run Track 4 (6-Year Blind Walk-Forward) & Track 6 (Real Broker Account Modes & Hard Stop-Out)
python tools/tradebench/score_wf6yr.py
python tools/tradebench/margin_and_broker_stress_v1.py

# 6. Append or verify cryptographic hash-chained live forward commitments
python tools/tradebench/live_forward_commit.py --commit
python tools/tradebench/live_forward_commit.py --verify

# 7. Run automated end-to-end integrity, causality & anti-leakage gate
python tools/tradebench/audit_integrity.py
```

**External Model Submission Schema (`build/tradebench_v1/responses/<model>.json`):**
```json
{
  "display_name": "YourModel-Name",
  "family": "cloud_llm",
  "params": "70B",
  "cost": "$0.50 / 1M",
  "offline_edge": false,
  "total_latency_ms": 18500.0,
  "predictions": {
    "E001": "WAIT",
    "X001": "EXIT_NOW",
    "T001": "REJECT_SPLIT_KEEP_ATOMIC"
  }
}
```

> **Risk & AI Honesty Notice:** Trading carries substantial risk of loss. Simulated, backtested, or out-of-sample benchmark results never guarantee future trading profit. Any AI model can fail during market regime shifts. Use strictly at your own risk and verify every file, model weight, and metric independently.
