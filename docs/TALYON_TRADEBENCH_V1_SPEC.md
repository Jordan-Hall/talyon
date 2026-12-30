# Talyon-TradeBench v1.4 — Public Benchmark Specification & Audit Protocol

**Talyon-TradeBench v1.4** is an open, vendor-agnostic, zero-leakage, cross-lab audited benchmark for evaluating **domain-specialized local trading AI models**, **classical ML & technical baselines (`HistGBDT`, `Logistic`, `EMA-20`, `RSI-14`, `Always BUY/SELL/WAIT`)**, and **general-purpose frontier cloud / open-weight LLMs** on real multi-asset financial decision making, trade-volume & Risk:Reward discipline, market-regime robustness, broker execution realism, and statistical significance under multiple testing. Different model families lead different tracks — Talyon-TradeBench v1.4 reports every win, every loss, and every null statistical result candidly without claiming universal superiority for any single model.

---

## Release History & Scientific Integrity Trail

> **v1.4 Scoring & Statistical Rigor Upgrade (29 December 2026):** Informed by modern 2024–2026 quantitative AI benchmarks (**StockBench**, **FINSABER / AI-Trader**, **InvestorBench**, **Quant-Arena**, **TradeMaster / FinRL**, and **AlphaForgeBench**), v1.4 unifies all scoring in a single canonical module (`tools/tradebench/metrics_v14.py`) with zero hardcoded web claims:
> - **Fair Trade-Volume & Risk:Reward Scoring:** Computes exact `Avg R:R` (`Avg Win R / |Avg Loss R|`), `E[R]/Trade` (`1× / 2× / 3×` spread stress), per-trade spread cost drag, `Trades/Yr` + opportunity participation %, 3 trade-frequency tiers (`HFT / Active Intraday 500+/yr`, `Active Swing 100–499/yr`, `Selective <100/yr`), and `Trade Score = Net R × min(1, √(Trades/Yr ÷ 250)) × clamp(Avg R:R ÷ 1.5, 0.50, 1.35)` for positive Net R (negative Net R stays unscaled so sparse cherry-picking is penalized without rescuing losing runs).
> - **Strictly Causal 4-Regime Diagnostics (FINSABER / StockBench-inspired):** Every blind track (Tracks 2-63, 3A, 3D, 4) splits model PnL and excess alpha over Buy-and-Hold across 4 closed-bar causal regimes (`Bull / Uptrend`, `Bear / Downtrend`, `Sideways / Chop`, `High-Vol / Expansion`).
> - **Buy-and-Hold Hurdle & Multiple-Testing Controls:** Adds excess alpha vs Buy-and-Hold (`α vs B&H`) with paired block/week bootstrap 95% CIs, matched-direction permutation tests (`luck_p` + Holm-Bonferroni `luck_p_holm`), **White's Reality Check (2000)**, and **Hansen's Superior Predictive Ability (SPA, 2005)** across all evaluated AI models simultaneously.
> - **Machine-Audited Web Integrity:** `audit_integrity.py` verifies exact parity between raw reports and `tradebench_public.json`, checks that causal regime bar/trade/PnL totals sum cleanly to track totals, and fails if stale pre-correction claims reappear in `web/src/pages/benchmarks.tsx`.
>
> **v1.3 Audit (27 December 2026):** Fixed Track 1A smoothed daily marks (recomputed baselines; Talyon stages blanked until retrained), Track 2 real closing bid/ask timed exits and `< 20`-day DSR suppression, Track 3/4/6 aligned edge order-flow inputs, Track 6 7-night swaps and exact ESMA/FCA leverage caps (`30:1` GBPJPY/EURJPY, `20:1` AUDUSD), and added **Track 3D (600 blind entries, 2024–2026)**.
>
> **v1.2 Correction (27 December 2026) & Gemini Full Blind Rerun (30 December 2026):** Rebuilt Tracks 3A, 3B, 4, and 6 blind snapshots via `snapshots.py` after discovering mislabelled v1.0–v1.1 snapshot keys; `audit_integrity.py` now enforces `corr(tape6_last_move, r1) > 0.98`. Old vs. corrected numbers are preserved in `docs/releases/tradebench_v1_2_correction.json`. On 30 December 2026, all 6 Google Gemini models (`gemini-4-neon`, `gemini-4-carbon`, `gemini-helium`, `gemini-4-hydrogen`, `gemini-pro-orchestrator-neon`, `gemini-pro-orchestrator`) were rerun strictly blind on the corrected Track 3 (224), Track 3D (600), and Track 4 (300 shuffled `Q001–Q300`, also feeding Track 6) packs via read-only pack chunks with zero key access (note: Antigravity's orchestrator endpoints report `gemini-flash-worker-agy` as the worker execution runtime, while the 4 direct Gemini models report exact `-high` execution).
>
> **Known Data & Simulation Limits:**
> - Historical minute archives have gaps (including March 2020 and brief DST clock shifts) that are being repaired.
> - Tracks 3, 4, and 6 fill at the signal bar's close and cap stops at `-1R` (ignoring gap-through-stop slippage). Track 6 uses one fixed stop dollar size per market (~55–80% of actual bar ATR stops) and charges full horizon swap even on early exits.
> - **Current Statistical Finding:** As of v1.4, **no evaluated AI model clears 5% multiple-testing significance (`Hansen SPA p < 0.05`) against `Always WAIT` on Tracks 2 (63-pack), 3A (120), 3D (600), or 4 (300)**. All positive blind-pack runs remain indistinguishable from sampling luck at current sample sizes and are reported honestly as such.

---

## 1. Anti-Bias & Anti-Leakage Invariants

Every track in Talyon-TradeBench v1.4 enforces nine non-negotiable, machine-audited rules (`python tools/tradebench/audit_integrity.py`):

1. **Zero Future Leakage (Purged Expanding Walk-Forward):** For every test year $y \in \{2021,\dots,2026\}$, all feature scalers, model weights, RL policies, and distilled students are fit strictly on samples whose trade exit timestamp satisfies `ts_exit < Jan 1 (y - 1)` and threshold-calibrated strictly on `y - 1` (`ts_exit < Jan 1 (y)`).
   - **Track 3 & 3D (`2024–2026`)** evaluate strictly pre-2024 frozen standalone weights (`nexus_v92_pre2024_edge.safetensors`, trained `< 2023-01-01`, calibrated on `2023`) AND explicitly publish per-year (`2024`, `2025`, `2026`) splits.
   - **Tracks 4 & 6 (`2021–2026`)** evaluate strictly purged per-year walk-forward standalone edge folds (`edge_fold_{2021..2026}.safetensors`) strictly from the blind `wf_pack_{yr}.json` snapshots (zero `.npz` teacher lookup on the blind leaderboard; legacy 650K `.npz` models are segregated into `non_blind_teacher_reference`).
2. **Strict Next-Bar Open Execution (`open[i+1]`), Unclipped Fees & True Gap-Through-Stop Fills:** Tracks 1A, 1B, 2, and 5 compute signals strictly at `close[i]` and execute at `open[i+1]`. Realized PnL always deducts unclipped `real_spread` (including a `10 bps` round-turn exchange taker fee floor on Binance M15 feeds).
3. **Strict Non-Overlapping Sequential Position Accounting:** Maximum **1 open position per market** at any time on Tracks 1A, 1B, and 2. Conservative intra-bar tie-breaking always checks **SL before TP** (and **breakeven SL before TP** after partial takes).
4. **Canonical Baselines & Disclosed Tabular Scope:**
   - **Track 1A & 1B** provide full per-fold tabular training matrices and include fitted ML + rule + naive baselines (`HistGBDT / LightGBM-class 16f OOS`, `Logistic 16f OOS`, `EMA-20 Trend`, `RSI-14 Mean-Reversion`, `Random 50/50`, `Always BUY`, `Always SELL`, `Always WAIT`).
   - **Blind JSON Snapshot Tracks 2, 3, 3D, 4 & 6** evaluate all models symmetrically against canonical zero-parameter baselines in [broker_specs.py](tools/tradebench/broker_specs.py): `Always BUY`, `Always SELL`, `Always WAIT`, `Classical EMA-20 Trend`, and `Classical RSI-14 MeanRev`.
   - **Track 3B Exits (`X001..X080`)** openly disclose the `TAKE_PARTIAL_50_BE` breakeven-runner rule while enforcing constant exit buttons `<= +1.0R` and conditional lookup oracle $\pi(\text{side}, \text{cur\_r}) \le +5.0\text{R}$.
5. **Separated Unmixed Primary Rankings — Zero Wrapper Asymmetry & Fair Activity/R:R Scoring:**
   - Raw unscaled **`1×` Real Spread Net R** and **`2×` / `3×` Spread Stress R** are always displayed alongside **Trade-Volume & R:R Weighted Score**, `Avg R:R`, `E[R]/Trade`, `Trades/Yr`, and 3 Frequency Tier filters (`HFT 500+/yr`, `Active Swing 100–499/yr`, `Selective <100/yr`).
   - **Track 3A (120 Blind Entries), Track 3B (80 Blind Exits), Track 3C (24 Agentic Traps), and Track 3D (600 Blind Entries)** are scored and ranked strictly separately.
   - Zero Talyon-only wrappers or regex bypasses.
6. **Strictly Causal 4-Regime Diagnostics (`metrics_v14.py`):**
   - Every bar is classified strictly from closed-bar snapshot inputs known BEFORE entry:
     - `high_vol`: `atr_sqz > 0.25` or `rng_atr > 0.80` (volatility expansion / turbulence)
     - `bull`: not `high_vol`, `ema > 0.30` and (`r12 > 0.20` or `teff > 0.20`)
     - `bear`: not `high_vol`, `ema < -0.30` and (`r12 < -0.20` or `teff < -0.20`)
     - `chop`: remaining low-trend range-bound bars
7. **Causal Symmetric Real-Broker Execution & Margin Stress (`Track 6`):**
   - One shared canonical specification ([broker_specs.py](tools/tradebench/broker_specs.py)) with realistic horizon holds (`16h` H1, `48h` H4), realistic ATR stop sizing (`$25.00` Gold 0.01-lot stop), missing crypto raw spread deduction, 7-night weekly FX swaps (Wed `3×`, weekend `0×`), ESMA/FCA leverage caps, strictly causal Pre-Trade Margin Guard (`sl_cash * 1.20`), and sequential forced stop-out liquidation (`DEAD = DEAD`).
8. **Fair Live-Measured Latency & Prompt-Cached API Costing (`cloud_costing.py`):**
   - Reads live-measured single-core pure-Rust speeds from `build/tradebench/rust_perf_bench.json` (`26.01 µs/bar` / `38,440 bars/s` Nexus-Nano; `272 tok/s` TradeLM INT8) and compares Uncached, 75% Prompt-Cached, and 10-Symbol Batched + Cached cloud costs symmetrically.
9. **Pure Standalone Open-Weight Reproducibility & Cryptographic Integrity:**
   - Every `.safetensors`, `.gguf` v3, and Opset-17/IR-9 `.onnx` weight must pass `verify_open_weights.py --strict` (`< 1e-5` max abs diff, `0.00e+00` sign-symmetry error).
   - `audit_integrity.py` verifies future-truncation causality (`0.00e+00`), standalone format parity, Track 3 neutrality, snapshot-chart correlation (`> 0.98`), daily mark-to-market accuracy, broker rules, append-only forward ledger, exact `tradebench_public.json` parity, causal regime accounting, zero stale web claims, and full SHA-256 manifest hashes.

---

## 2. Benchmark Tracks

| Track | Scope | Markets & Data | Key v1.4 Diagnostics |
| :--- | :--- | :--- | :--- |
| **Track 1A — Global Daily Macro** | 30-Year Purged Walk-Forward (`1996–2026`, OOS `2021–2026`, Locked `2024–2026`) | 45 global equities, ETFs, indices, FX, commodities, crypto (`299,666` bars) | `Avg R:R`, `E[R]/Trade`, `1×/2×/3×` spread, `α vs B&H`, Trade Score, Frequency Tiers, daily-marked Sharpe/DSR |
| **Track 1B — Real FX Tick Microstructure** | 8-Year Real Bid/Ask Tick Replay (`2018–2026`, OOS `2021–2026`, Locked `2024–2026`) | 4 FX majors (`EURUSD, GBPUSD, USDJPY, AUDUSD`, `873.7M` raw ticks) | Real bid/ask spread + signed tick-CVD, `Avg R:R`, Trade Score, Frequency Tiers |
| **Track 2 — Recent Live All-Tick Zero-Shot** | Synchronized UTC window (`2026-11-01 22:00 → 2026-11-13 22:00`, 12 days post-cutoff) | **21 markets** (**13 unseen** + **8 core**): HistData real L1 Bid/Ask ticks + Binance M15 (`10 bps` taker floor) | Full tape + 63-item blind pack, `Avg R:R`, `α vs B&H`, 4 causal regimes, White RC & Hansen SPA |
| **Track 3 — 224-Item Blind Gauntlet (3A / 3B / 3C)** | 120 blind entries + 80 factorially balanced exits + 24 vendor-neutral traps | 10 liquid markets (`2024–2026`, `2.84 yrs`), shuffled IDs, quarantined key | Separated 3A / 3B / 3C rankings, `Avg R:R`, Trade Score, 4 causal regimes, ISO-week White RC & Hansen SPA |
| **Track 3D — 600-Item Extended Blind Entries** | 600 blind entries (`2024–2026`, `2.87 yrs`, 144 ISO weeks) | 10 liquid markets, ranked at `2×` spread stress | `Avg R:R`, `E[R]/Trade`, Trade Score, 4 causal regimes, matched-direction permutation (`luck_p_holm`), White RC & Hansen SPA |
| **Track 4 — 6-Year Strictly Blind Walk-Forward** | 300 unseen bars (`2021–2026`, `5.91 yrs`, 209 unique UTC days) | `BTCUSD, ETHUSD, GBPJPY, SPX500` | Per-year purged edge folds, UTC day-clustered Sharpe/Sortino/DSR (`n_trials=20`), 4 causal regimes, Stationary Block White RC & Hansen SPA |
| **Track 5 — Live Forward Cryptographic Audit** | Forward-only SHA-256 hash-chained commit-reveal ledger (`live_forward_commit.py`) | Live Binance M15 feeds (`int(close_ts) < now_ms`, unclipped `10 bps`) | Append-only git-verified hash chain committed before future bars close |
| **Track 6 — Causal Retail Broker Stress Modes** | Empirical live broker spreads + real `16h/48h` 7-night Swaps + full crypto spread + `100%` MC / `50%` `DEAD = DEAD` | `$100 / $500 / $5,000 / $10,000` under Mode A (Raw ECN), Mode B (Retail Margin), Mode C (3× Flash-Crash) | Causal Pre-Trade Margin Guard (`sl_cash * 1.20`), `LOCK` gate, matched Track 4 `Avg R:R` & Trade Tier |

---

## 3. Trade-Volume, Risk:Reward & Multiple-Testing Formulas (`metrics_v14.py`)

- **Average Risk-to-Reward (`Avg R:R`):**
  $$\text{Avg R:R} = \frac{\mathbb{E}[r_i \mid r_i > 0]}{\mathbb{E}[|r_i| \mid r_i < 0]} \equiv \text{PF} \cdot \frac{1 - w}{w}$$
- **Expectancy & Spread Stress:**
  $$E[R]_{1\times} = \frac{\text{Net } R_{1\times}}{N_{\text{trades}}}, \quad \text{Cost Drag/Trade} = \frac{\text{Net } R_{1\times} - \text{Net } R_{2\times}}{N_{\text{trades}}}, \quad \text{Net } R_{3\times} = 2\,\text{Net } R_{2\times} - \text{Net } R_{1\times}$$
- **Trade-Volume & R:R Weighted Score:**
  $$\text{ActivityFactor} = \min\!\left(1.0,\;\sqrt{\frac{\text{Trades/Yr}}{250}}\right), \qquad \text{RRFactor} = \text{clamp}\!\left(\frac{\text{Avg R:R}}{1.5},\; 0.50,\; 1.35\right)$$
  $$\text{TradeScore} = \begin{cases} \text{Net } R \times \text{ActivityFactor} \times \text{RRFactor} & \text{if Net } R > 0 \\ \text{Net } R & \text{if Net } R \le 0 \end{cases}$$
- **Frequency Tiers:** `HFT / Active Intraday (500+/yr)`, `Active Swing (100–499/yr)`, `Selective / Low-Freq (<100/yr)`.
- **Multiple-Testing Controls:**
  - **Paired Null-Centered Block Bootstrap (`2,000` resamples):** ISO-8601 week clusters on Tracks 3A/3D, Politis–Romano stationary block (`L=5`) on Track 4 UTC calendar days, reporting uncentered 95% CIs and two-sided p-values against both `Always WAIT` and `Always BUY`.
  - **Matched-Direction Permutation Test (`luck_p`, `luck_p_holm`):** Permutes each model's exact `(n_buy, n_sell)` vector across bars (`5,000–20,000` permutations) to separate genuine timing skill from directional bull/bear drift, with Holm-Bonferroni correction across evaluated AI models.
  - **White's Reality Check (2000) & Hansen's SPA (2005):** Shared bootstrap matrix across all $M$ active non-baseline AI models simultaneously (studentized with Hansen's consistent recentering threshold $-\hat{\omega}_k \sqrt{2 \log \log T}$) against both `Always WAIT` and `Always BUY`.
  - **Deflated Sharpe Ratio (DSR, Bailey & López de Prado 2014):** Explicit `n_trials >= 20` and cross-sectional variance, suppressed (`null`) below 20 unique trading days.

---

> **Risk & AI Honesty Notice:** Trading carries substantial risk of loss. Simulated, backtested, or out-of-sample benchmark results never guarantee future trading profit. Any AI model can fail during market regime shifts, flash crashes, or liquidity gaps. Use strictly at your own risk and independently verify all code, weights, and metrics.
