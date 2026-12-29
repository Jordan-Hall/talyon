# Talyon-TradeBench v1.1 — Public Benchmark Specification & Audit Protocol

**Talyon-TradeBench v1.1** is an open, vendor-agnostic, zero-leakage, cross-lab audited benchmark for evaluating **domain-specialized local trading AI models**, **classical ML baselines (`HistGBDT`, `Logistic`, `EMA-20`, `RSI-14`)**, and **general-purpose frontier cloud / open-weight LLMs** on real multi-asset financial decision making, live trade management, broker execution realism, and risk safety. Different model families lead different tracks — Talyon-TradeBench v1.1 reports every win and every loss candidly without claiming universal superiority for any single model.


> **v1.2 correction (27 December 2026).** In v1.0 and v1.1, the snapshot numbers in Tracks 3A, 3B and 4 had the wrong names (for example, `r1` was tick activity and `rsi` was a 5-minute return). Results on those tracks, and on Track 6 which uses Track 4, were not valid for any model or indicator baseline. v1.2 keeps the same bars and outcomes and rebuilds the snapshots with `snapshots.py`; `audit_integrity.py` now fails if the numbers do not match the chart. Old and new scores are in `docs/releases/tradebench_v1_2_correction.json`. Gemini models have not been rerun yet.
>
> **v1.3 audit (27 December 2026).** A recalculation from raw prices reproduced the Track 1 trades and net R, and found these faults, now fixed:
>
> - **Track 1A:** Sharpe, Sortino, drawdown and deflated Sharpe were smoothed; Sharpe was about 2.4 times too large. Baselines are recomputed. The four Talyon stages are blank until they are retrained.
> - **Track 2:** timed exits now pay the real closing bid or ask. Deflated Sharpe is blank because 13 days is too short.
> - **Tracks 3, 4 and 6:** the Talyon edge weights are retrained on the same order-flow and spread inputs they are scored on.
> - **Track 5:** one entry, all WAIT, so there is no live result. The ledger was restarted twice before it; one discarded entry held a losing trade.
> - **Track 6:** swap is charged for 7 nights a week, not 9. Leverage is 30:1 for GBPJPY and EURJPY and 20:1 for AUDUSD.
>
> Old and new values are side by side under `v1_3_audit` in the correction file.
>
> **Known limits.** Tracks 3, 4 and 6 fill at the signal bar's close, and a stop always costs exactly 1R even when price gaps past it. Track 6 uses one fixed stop size per market; real stops on these bars were about 55 to 80% of that size, so its costs are understated relative to risk. It also charges swap for the full 16 or 48 hours even when a trade closes early.
>
> **New Track 3D:** 600 blind entries over 10 markets (2024-2026), scored at double spread and tested against luck, because 63 to 300 bars are too few to separate models. As of this date no model shows a proven edge on it.
>
> **Claude models:** Opus 5.6 and 5.5, Sonnet 5.6 and 5.5, and Haiku 5.5, high effort, one run, all tools off. For Track 4, item ids are renamed and shuffled because the original ids contain the year.

---

## 1. Anti-Bias & Anti-Leakage Invariants

Every track in Talyon-TradeBench v1.1 enforces eight non-negotiable, machine-audited rules (`python tools/tradebench/audit_integrity.py`):

1. **Zero Future Leakage (Purged Expanding Walk-Forward):** For every test year $y \in \{2021,\dots,2026\}$, all feature scalers, model weights, RL policies, and distilled students are fit strictly on samples whose trade exit timestamp satisfies `ts_exit < Jan 1 (y - 1)` and threshold-calibrated strictly on `y - 1` (`ts_exit < Jan 1 (y)`).
   - **Track 3 (`2024–2026`)** evaluates strictly pre-2024 frozen standalone weights (`nexus_v92_pre2024_edge.safetensors`, trained `< 2023-01-01`, calibrated on `2023`) AND explicitly publishes per-year (`2024`, `2025`, `2026`) splits.
   - **Tracks 4 & 6 (`2021–2026`)** evaluate strictly purged per-year walk-forward standalone edge folds (`edge_fold_{2021..2026}.safetensors`) strictly from the blind `wf_pack_{yr}.json` snapshots (zero `.npz` teacher lookup on the blind leaderboard; legacy 650K 50f+ticker `.npz` models are segregated into `non_blind_teacher_reference`).
2. **Strict Next-Bar Open Execution (`open[i+1]`), Unclipped Fees & True Gap-Through-Stop Fills:** Tracks 1A, 1B, 2, and 5 compute signals strictly at `close[i]` and execute at `open[i+1]`. While neural input feature `X[:, 14]` (`spr_atr`) is bounded to `[0, 0.5]`, **realized PnL always deducts unclipped `real_spread`** (including a `10 bps` round-turn exchange taker fee floor on Binance M15 feeds, explicitly labeled `Binance_M15_HeuristicSpread_10bpsTaker` vs HistData real L1 Bid/Ask tick quotes).
3. **Strict Non-Overlapping Sequential Position Accounting:** Maximum **1 open position per market** at any time on Tracks 1A, 1B, and 2. Conservative intra-bar tie-breaking always checks **SL before TP** (and **breakeven SL before TP** after partial takes).
4. **Canonical Baselines & Disclosed Tabular Scope:**
   - **Track 1A & 1B** provide full per-fold tabular training matrices and include all fitted ML + rule + naive baselines (`HistGBDT / LightGBM-class 16f OOS`, `Logistic 16f OOS`, `EMA-20 Trend`, `RSI-14 Mean-Reversion`, `Random 50/50`, `Always BUY`, `Always SELL`, `Always WAIT`).
   - **Blind JSON Snapshot Tracks 2, 3, 4 & 6** provide anonymized single-bar JSON snapshots (no per-fold tabular training matrix in the pack) and evaluate all models symmetrically against canonical zero-parameter baselines defined in one shared module ([broker_specs.py](tools/tradebench/broker_specs.py)): `Always BUY`, `Always SELL`, `Always WAIT`, `Classical EMA-20 Trend`, and `Classical RSI-14 MeanRev` (identical ungated rules across every track).
   - **Track 3B Exits (`X001..X080`)** openly disclose the `TAKE_PARTIAL_50_BE` breakeven-runner rule (`cur_r >= 0.30` locks 50% at `cur_r` and trails 50% uncapped to horizon with `-0.06R` BE stop) in `tradebench_v1_pack.json` so all models share identical mechanics, while enforcing constant exit buttons `<= +1.0R` and conditional lookup oracle $\pi(\text{side}, \text{cur\_r}) \le +5.0\text{R}$.
5. **Separated Unmixed Primary Rankings — Zero Wrapper Asymmetry & Zero Speed/Cost Inflation:**
   - **Standardized Primary Ranking Metric Across ALL Tracks:** Raw unscaled **`1×` Real Spread Net R** (with `2×` spread stress reported side-by-side; `0`-trade Profit Factor is `0.0` / rendered `'—'`, never `null` sorted as `∞`).
   - **Track 3A (120 Blind Entries), Track 3B (80 Blind Exits), and Track 3C (24 Vendor-Neutral Agentic Traps)** are scored and ranked **strictly separately** — heterogeneous full-trade entry R and incremental exit alpha are NEVER summed into a single primary rank or distorted by a `0–100` scaling formula.
   - **Zero Hidden Wrappers or Regex Bypasses:** Talyon's Track 3 evaluator (`eval_talyon_v1.py`) applies zero Talyon-only spread gates (`spr > 0.06/0.08` deleted) and runs ALL 24 Track 3C items (`T001..T024`) end-to-end through `TradeLM v9.2` with whole-word boundary matching.
6. **Causal Symmetric Real-Broker Execution & Margin Stress (`Track 6`):**
   - Uses one shared canonical specification ([broker_specs.py](tools/tradebench/broker_specs.py)) with realistic horizon holds (`16h` H1, `48h` H4), realistic ATR stop sizing (`$25.00` Gold 0.01-lot stop), full missing crypto raw spread deduction (`+7.55 bps` BTC / `+4.50 bps` ETH), and **positive retail CFD financing swaps on BOTH long and short crypto legs** (never inverting swaps into a doubled stress rebate).
   - Evaluates **EVERY blind model & baseline** under **BOTH `Guard OFF` and `Guard ON`** using a strictly causal Pre-Trade Margin Guard (scheduled stop risk `sl_cash * 1.20` — zero future `mae_cash` peeking!), sequential forced stop-out liquidation (`DEAD = DEAD`, settling all remaining open positions), no false margin calls on pre-trade `margin_rejects`, and an `INSUFFICIENT_CAPITAL_LOCKED` status whenever `< 25%` of signals or `< 10` trades execute.
7. **Fair Live-Measured Latency & Prompt-Cached API Costing (`cloud_costing.py`):**
   - Reads live-measured single-core pure-Rust speeds from `build/tradebench/rust_perf_bench.json` (`26.01 µs/bar` / `38,440 bars/s` Nexus-Nano; `272 tok/s` TradeLM INT8), applies realistic `200 µs` HTTP/TLS overhead and non-zero hosted KV-cache cost (`$0.015/1M`), and reconciles `saas_fleet_sizing` dynamically from measured throughput.
   - Deducts ONLY proportional **actual-call** prompt-cached API cost on finite sample packs (no `416×` or `1,000×` unscaled annual extrapolations!) and compares Uncached, 75% Prompt-Cached, and 10-Symbol Batched + Cached rates symmetrically across providers.
8. **Pure Standalone Open-Weight Reproducibility & Cryptographic Integrity:**
   - Every `.safetensors`, `.gguf` v3, and Opset-17/IR-9 `.onnx` weight must pass `verify_open_weights.py --strict` (`< 1e-5` max abs diff, `0.00e+00` sign-symmetry error).
   - `audit_integrity.py` verifies future-truncation causality (`0.00e+00`), standalone format parity, Track 3 neutrality, and full SHA-256 manifest hashes across all benchmark scripts, blind packs, reports, costing outputs, and weights.

---

## 2. Benchmark Tracks

| Track | Scope | Markets & Data | Key Invariant |
| :--- | :--- | :--- | :--- |
| **Track 1A — Global Daily Macro** | 30-Year Purged Walk-Forward (`1996–2026`, OOS `2021–2026`, Locked `2024–2026`) | 45 global equities, ETFs, indices, FX, commodities, crypto (`299,666` bars) | Separate daily-trained model (`nexus_v92_daily_edge`), non-overlapping `open[i+1]` with true gap fills, vs 7 baselines incl. `HistGBDT` & `Logistic` |
| **Track 1B — Real FX Tick Microstructure** | 8-Year Real Bid/Ask Tick Replay (`2018–2026`, OOS `2021–2026`, Locked `2024–2026`) | 4 FX majors (`EURUSD, GBPUSD, USDJPY, AUDUSD`, `873.7M` raw ticks) | Separate tick-trained model (`nexus_v92_30yr_edge`), real bid/ask spread + signed tick-CVD, never pooled with Daily |
| **Track 2 — Recent Live All-Tick Zero-Shot** | Synchronized UTC window (`2026-11-01 22:00` → `2026-11-13 22:00`, post-cutoff) | **21 markets** (**13 unseen** + **8 core**): HistData real L1 Bid/Ask ticks + Binance M15 with unclipped `10 bps` taker floor | Exact same UTC window across all 21 markets; strictly blind `63`-item Fisher–Yates shuffled pack (`39` unseen / `24` core) |
| **Track 3 — 224-Item Blind Gauntlet (3A / 3B / 3C)** | 120 blind entries + 80 factorially balanced exits + 24 vendor-neutral traps | 10 liquid markets (`2024–2026`), shuffled IDs, quarantined key | Strictly pre-2024 frozen standalone weights; separated 3A / 3B / 3C rankings; ISO-8601 Monday–Sunday week null-centered two-sided bootstrap |
| **Track 4 — 6-Year Strictly Blind Walk-Forward** | 300 unseen bars (`2021–2026`, 50/yr across `209` unique UTC days) | `BTCUSD, ETHUSD, GBPJPY, SPX500` | Strictly blind 15f leaderboard (per-year purged edge folds `2021..2026`); UTC day-clustered Sharpe/Sortino/DSR (`n_trials=20`); dual `1×`/`2×` two-sided bootstrap |
| **Track 5 — Live Forward Cryptographic Audit** | Forward-only SHA-256 hash-chained commit-reveal ledger (`live_forward_commit.py`) | Live Binance M15 feeds (`int(close_ts) < now_ms`, unclipped `10 bps` `spr_px`) | Chained `prev_commitment_sha256` + `weights_sha256` committed *before* future bars close; one entry so far, no trades to score |
| **Track 6 — Causal Retail Broker Stress Modes** | Empirical live broker spreads + real `16h/48h` 17:00 EST Swaps (Wed `3×`) + full crypto spread + `100%` MC / `50%` `DEAD = DEAD` | `$100 / $500 / $5,000 / $10,000` under Mode A (Raw ECN), Mode B (Retail Margin), Mode C (3× Flash-Crash) | Causal Pre-Trade Margin Guard (`sl_cash * 1.20`, zero `mae_cash` peek), `LOCK` gate (`< 25%` exec or `< 10` trades), blind roster + all baselines |

---

## 3. Statistical Rigor

Every reported track includes:
- **Risk-adjusted performance:** Net R (`1×` primary & `2×` stress), Win Rate %, Profit Factor (`0.0` / `'—'` when `trades == 0`), Annualized Sharpe (calendar-day clustered on multi-symbol tracks), true Sortino, Max Drawdown (`R` and `%`), and BUY vs SELL attribution.
- **Null-Centered Two-Sided Paired Block Bootstrap (`2,000` resamples):** True Monday–Sunday ISO-8601 week clustering on Track 3, UTC calendar-day Politis–Romano stationary block bootstrap (`L=5`) on Track 4 (for both `1×` and `2×`), and `L=20` / `L=5` on Tracks 1 & 2, reporting both uncentered 95% CIs and null-centered two-sided p-values.
- **Exact Deflated Sharpe Ratio (DSR)** (Bailey & López de Prado, 2014) with `n_trials >= 20` on Track 4, `25` on Track 1, and empirical cross-sectional trial variance. Left blank under 20 days.

---

> **Risk & AI Honesty Notice:** Trading carries substantial risk of loss. Simulated, backtested, or out-of-sample benchmark results never guarantee future trading profit. Any AI model can fail during market regime shifts, flash crashes, or liquidity gaps. Use strictly at your own risk and independently verify all code, weights, and metrics.
