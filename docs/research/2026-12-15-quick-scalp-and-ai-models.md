# Quick In-and-Out Scalping Study & Local AI Model Upgrades (2026-12-15)

## 1. Quick In-and-Out Scalping Research (`XAUUSD` & `BTCUSD`, M5 / M15)

### Data & Real-Cost Assumptions
- **Gold M5 (`data/xauusd_m5.csv`):** 101,338 real VantageMarkets M5 bars (Apr 2025 – Sep 2026), actual per-bar `spread_price` (median `$0.19`) + `$0.07/oz` round-trip commission (`$0.26` RT ≈ 2.6 pips), conservative SL-before-TP fills, next-bar-open entry verified.
- **Bitcoin M5 (`data/btcusd_m5.csv`):** 101,261 real VantageMarkets M5 bars (Sep 2025 – Sep 2026), actual per-bar `spread_price` (`$16.94` median) + `$2.00` RT slippage.
- **Split:** Strict chronological 60% In-Sample / 40% Out-of-Sample holdout + 4 chronological quarters.

### What Failed (and Why)
1. **Tight stops (`$1.50–$3.50`) on Gold M5:** All 13 naive scalpers lost (`-7.2R` to `-255.4R`, PF `0.32–0.98`) because `$0.26` RT cost taxes **8–13% of 1R** on every trade.
2. **Fading breakouts/sweeps on Gold M5:** Even with wider stops, `Sweep + Reclaim` (`-212.9R`), `Asia Sweep Reclaim` (`-85.7R`), and `PDH/PDL FailBreak` (`-53.8R` to `-63.2R`) bled consistently. Gold trends hard when levels break.

### Winner Added to Strategy Library: `lib_gold_m5_vwap_ema_scalp`
**Gold M5 VWAP + EMA 9/21 Quick Scalp** (Alert mode by default in `crates/talyon-core/src/rules/strategy_library.json`):
- **Entry:** M5 `EMA 9` crosses `EMA 21` during London/NY (`07:00–17:00 UK`), with H1 EMA 20/50 trend aligned, on the right side of intraday day VWAP (`VwapSide`), no unmitigated opposing FVG within `1.5 ATR` (`AwayFromOpposingFvg`), and active volatility (`ATR(14) >= 30 pips` and `>= 60th` rolling percentile).
- **Stop:** `1.8 × ATR` (keeps round-trip spread+commission `< 6%` of 1R).
- **Exit:** `2.0R` take profit, or hard time-stop after **16 M5 candles (80 minutes)** so trades stay quick in and out.

| Variant (Next-Bar-Open, Real Spread) | Trades | Net R | PF | WR | Max DD | Avg Hold | IS (60%) | OOS (40%) | Quarters+ | Bootstrap P(>0) |
|---|---:|---:|---:|---:|---:|---:|---|---|---:|---:|
| **XAUUSD M5 — 2.0R TP, 80m stop** | 213 | **+55.7R** | **1.65** | 51.2% | 7.5R | 53m | +26.1R (PF 1.62) | **+29.7R (PF 1.68)** | **4/4** | **99.9%** (`t=3.16`) |
| **XAUUSD M5 — 1.5R TP, 80m stop** | 214 | **+51.3R** | **1.63** | 54.2% | 5.1R | 47m | +26.8R (PF 1.66) | **+24.5R (PF 1.59)** | **4/4** | **100.0%** (`t=3.26`) |
| **XAUUSD M5 — 3× Cost Stress ($0.69 RT)** | 147 | **+33.6R** | **1.56** | 49.7% | 6.9R | 54m | +10.1R (PF 1.41) | **+23.5R (PF 1.67)** | **4/4** | **99.2%** (`t=2.33`) |

- **Parameter-neighborhood stability:** 25/25 cells across `EMA 7..12 / 18..26` profitable; 13/18 calendar months positive (worst month `-4.27R`).
- **Ablation proof:** Removing `AwayFromOpposingFvg` drops PF `1.49 → 1.18`; removing `VwapSide` drops PF `1.49 → 1.13`; removing the volatility filter collapses PF `1.49 → 1.03` and quadruples drawdown (`7.9R → 27.0R`).
- **Exact Rust `talyon-library` engine replay (`101,338` XAUUSD M5 bars):** **`331 trades, +12.1R, PF 1.07, halves -2.2R / +14.3R` (`mixed`)** — positive overall and strong in the second half, but does **not** yet pass the strict 564-try deflated-Sharpe walk-forward gate. Kept in **Alert mode only** by default.
- **Secondary M15 runner-up:** `EMA 9/21 Pullback + HTF + VWAP + Flow + FVG` (`1.5R`) held 4/4 quarters on `XAUUSD M15` (`+13.5R, PF 1.39, 97m`) and was also positive on `BTCUSD M15` (`+8.1R, PF 1.19, OOS PF 1.47`).

---

## 2. Decision Models v3 (`swing.json` & `scalp.json`)

Upgraded `crates/talyon-core/src/trade_model.rs` and `tools/train_gpu.py` from 8 raw features / 1 hidden layer / close-return labels to:
- **24 strictly causal features** (returns, EMA 9/21/50/200 slopes, RSI14, intraday VWAP distance & momentum, 3-bar flow delta, volatility regime, PDH/PDL position, Donchian 20/50 position, opposing-FVG bias, FullEngulfing/wick balance, London/NY session indicator, momentum acceleration, range expansion).
- **Triple-Barrier labeling** (real conservative `TP` hit before `SL` after spread, instead of noisy close-to-close).
- **2-hidden-layer MLP (`24 → 128 → 64 → 3`, 11,651 params)** trained with AdamW + Dropout + cosine LR decay (backward-compatible with legacy 8-feature models in Rust).

| Model | Data | Holdout Log-Loss vs Base | Edge Gain vs v1 | Real-Spread Holdout Trade Sim (`p >= 0.45`) | Live Hub URL |
|---|---|---|---|---|---|
| `swing.json` | 22 series (H1/D1 FX, Gold, Indices, Crypto, Commodities; 169,814 train / 72,791 holdout) | **1.0645 < 1.0719** (`+0.0074`) | **3.4× stronger** (was `+0.0022`) | **423 trades, +22.2R, PF 1.10** *(ep 10 peak: PF 1.49, +31.2R)* | `/v1/models/swing.json` (124 KB, HTTP 200) |
| `scalp.json` | Real-spread `XAUUSD M5` + `BTCUSD M5` (141,766 train / 60,759 holdout) | **1.0943 < 1.0988** (`+0.0045`) | **New** (previously missing; v2 was PF 0.83) | **29 high-conviction trades, +4.3R, WR 48.3% @ 1.5R TP, PF 1.28** | `/v1/models/scalp.json` (124 KB, HTTP 200) |

Both remain advisory/confluence-only (`sends_orders = false`).

---

## 3. Small Trading LLM v2 (`trade_lm.json`)

Upgraded `crates/talyon-core/src/trade_lm.rs`, `decision.rs`, `engine.rs`, `api.rs`, and `tools/train_trade_lm.py`:
- **Architecture:** Causal self-attention + learned positional embeddings + FFN residual block (`D=128, FFN=256, CTX=48, V=645`, **286,981 parameters**, `2.7 MB` JSON, `<2 ms` pure-Rust CPU inference, zero external dependencies).
- **Training:** 28 epochs AdamW on 8,135 pairs (exhaustive review-controller state traces + conversational trading Q&A dialogues + desk research & education lines).
  - Training loss: **`6.449 → 0.0076`** (Q&A loss **`0.0001`**).
  - Holdout review-controller routing accuracy: **`100.00%`** (154/154 unseen scenarios; fixed the `controller_prompt` truncation bug via `decision::lm_state_prompt`).
- **Auto-load & direct chat:**
  - `TradeLm::load_installed()` loads `TALYON_MODELS_DIR/trade_lm.json` (falling back to `GD_MODELS_DIR` or `data/models/trade_lm.json`) automatically.
  - Added `POST /decision/lm/chat` (`{"prompt": "..."}`) in `talyon-core` and interactive CLI `tools/chat_trade_lm.py`.
  - Model weights are published to the configured model host at `/v1/models/trade_lm.json`.
- **Note on open-ended conversation:** `trade_lm.json` (287K params) is a fast, zero-dependency specialist for review routing and grounded desk Q&A; for free-form open-ended chat & Pine Script generation on mobile, use the existing on-device `Gemma 4 E2B` / `Qwen2.5-Coder` GGUF tiers in `ModelConfig.kt` or BYOK/T3 harness.

---

## 4. 9-Year Real-Tick Validation (2018–2026), Strictly Unseen Oct–Dec 2026 Candles & Pure Raw-Candle Model Benchmark

### A. 9-Year Gold M5 Scalping Validation (`566,004` real tick candles from `tick-archive`, `2018-01 → 2026-11` + `13,375` strictly unseen live `GC=F` 5m bars `2026-10-06 → 2026-12-15`)
| Strategy | 9-Year Real Ticks (`2018–Nov 2026`) | Years Positive | Strictly Unseen Live (`Oct–Dec 15, 2026`) |
|---|---|---:|---|
| **`V3` EMA 9/21 + H1 EMA20/50 + VWAP + Flow + Opposing-FVG (`2.0R`, 80m)** | **264 trades, +35.9R, PF 1.31, WR 49.2%, DD 10.6R, 57m** | **6 / 8** | **14 trades, +3.1R, PF 1.64, WR 57.1%, DD 2.8R, 55m** |
| `V1` EMA 9/21 + VWAP + Flow + Opposing-FVG (`2.0R`, 80m, no H1 filter) | 421 trades, +56.4R, PF 1.31, WR 48.7%, DD 11.1R, 57m | 4 / 8 | 28 trades, +3.0R, PF 1.26, WR 50.0%, DD 3.8R, 55m |
| `V4` Pure Price-Action `FullEngulf + BO10 + FVG` | 235 trades, -9.4R, PF 0.92, DD 18.8R | 5 / 7 | 18 trades, +3.9R, PF 1.43 |
| `V5` Pure Price-Action `3-Soldier NY BO20` | 411 trades, -29.3R, PF 0.87, DD 44.5R | 3 / 8 | 28 trades, -1.0R, PF 0.93 |
| `V6` Pure Price-Action `PDH/PDL StrongClose + FVG` | 233 trades, 0.0R, PF 1.00, DD 18.7R | 3 / 8 | 7 trades, -1.3R, PF 0.67 |

- `lib_gold_m5_vwap_ema_scalp` in `strategy_library.json` has been upgraded to the `V3` configuration (`EmaTrend(20, 50, H1)`, `AtrBand(min_pips: 30.0)`, `min_atr_percentile: 60.0`), still in Alert mode by default.

### B. Pure Raw Candles Only (Zero Indicators) vs 24-Feature Indicator/Structure Model (`tools/train_candle_model.py`)
- **Pure Raw-Candle input:** Last `W = 16` closed candles normalized solely by the window's median bar range (`16 × 6 = 96` raw OHLC geometry inputs — zero EMA/RSI/VWAP/ATR) into a `96 → 128 → 64 → 3` Triple-Barrier MLP.
- **Strict 3-way chronological split:** Train / Val (early stopping) / **Strictly Unseen Test** (never touched during training or model selection).

| Benchmark | Model | Val Edge (Log-Loss) | Strictly Unseen Edge | Live Oct–Dec 2026 Unseen |
|---|---|---|---|---|
| **Multi-Market Swing** (11 H1 + 5 D1; `41,098` unseen bars) | Pure Raw Candles (96 raw inputs) | `+0.0010` (`-21.1R`, PF 0.81) | `+0.0011` (`+18.5R`, PF 1.21) | — |
| **Multi-Market Swing** | **24-Feature Indicators + Structure (v3)** | **`+0.0089`** (`+24.3R`; `p≥0.50: +16.6R, PF 2.79`) | **`+0.0064`** (`+5.6R`; **`p≥0.50: +2.0R, PF 1.63`**) | — |
| **9-Year XAUUSD M5** (Train 2018–2024 `446k`, Val 2025 `64k`, Unseen 2026 `55k`) | Pure Raw Candles (96 raw inputs) | `+0.0036` (`0t`) | `+0.0031` (`6t, -3.8R`) | `+0.0024` (`2t, -2.1R`) |
| **9-Year XAUUSD M5** | **24-Feature Indicators + Structure (v3)** | **`+0.0073`** (`1t`) | **`+0.0050`** (`9t, -1.3R`) | `+0.0022` (`3t, -0.7R`) |

**Conclusion:** Pure raw candles carry a real, out-of-sample micro-signal even on brand-new unseen 2026 gold candles (`+0.0024–0.0031`), proving the models aren't merely memorizing history — **but** our 24-feature structure/VWAP/FVG/flow model beats pure raw candles by **2× on 9-year M5** and **5.8×–8.9× on Swing**, so v3 (`swing.json` & `scalp.json`) remains the deployed production model.

