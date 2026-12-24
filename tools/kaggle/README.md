# Talyon Kaggle GPU Training Suite

Use Kaggle's free **GPU T4 x2 / P100** quota (30 hrs/week) to train and export all three Talyon on-device AI models with zero local GPU cost:

1. **Decision Models v3 (`swing.json`, `scalp.json`)** — 24-feature strictly causal Triple-Barrier MLP (`tools/train_gpu.py`) loaded natively by `crates/talyon-core/src/trade_model.rs` on Android, iOS, Desktop, and Web/Hub.
2. **In-Rust `TradeLM` (`trade_lm.json`)** — compact (<4 MB, <2 ms CPU) causal transformer (`tools/train_trade_lm.py`) for review-controller routing & plain-English trading Q&A.
3. **Small English Trading & Training Coach LLM (`talyon-coach-q4_k_m.gguf`)** — fine-tuned on `HuggingFaceTB/SmolLM2-360M-Instruct` (~250 MB Q4_K_M) or `Qwen/Qwen2.5-1.5B-Instruct` (~950 MB Q4_K_M) via `tools/kaggle/train_english_coach.py` for general offline plain-English trading education & coaching.

## Quick Start (3 Steps)

1. Upload [`talyon_kaggle_train.ipynb`](talyon_kaggle_train.ipynb) to [kaggle.com/code](https://www.kaggle.com/code).
2. In the right sidebar, set **Accelerator → GPU T4 x2** (or P100) and **Internet → On**, then click **Run All**.
3. Download `/kaggle/working/talyon-models.tar.gz` and extract into your `talyon-hub` models directory (`data/models/`), which serves every device automatically via `GET /v1/models/<file>`.

## Automated pipeline (recommended)

`tools/kaggle/pipeline/` runs everything headless through the Kaggle API, with no notebook clicking and no bridge token. The training data comes from the local tick archive.

```bash
pip install kaggle                      # token in ~/.kaggle/kaggle.json
python tools/kaggle/pipeline/run.py prepare          # tick archive -> 1-minute caches + bars (build/kaggle/data)
python tools/kaggle/pipeline/run.py upload           # private dataset <user>/talyon-train-data
python tools/kaggle/pipeline/run.py push --stages markets,swing,scalp,trade_lm
python tools/kaggle/pipeline/run.py status
python tools/kaggle/pipeline/run.py fetch            # -> build/kaggle/output
python tools/kaggle/pipeline/run.py resume           # continue a run that hit the time limit
python tools/kaggle/pipeline/run.py gate             # evidence-gate table
python tools/kaggle/pipeline/run.py publish --yes    # back up and install on the hub
```

- **Evidence gate.** Every per-market model is retrained with yearly walk-forward folds (`--walk-forward-from`). It may only call trades on the AI desk if, across unseen years, it makes at least 50 trades, has pooled PF ≥ 1.10, ends net positive and is positive in at least 2/3 of the years. Otherwise it is marked research-only and the desk WAITs. The same gate (`market_models::evidence_gate`) applies to discovered rules and the global swing/scalp models.
- **Checkpoints.** Each stage writes `done/` markers. `resume` re-uploads the previous output as the `talyon-train-state` dataset, so a run that hit the session limit continues from where it stopped.
- **Publish.** Market models are always installed (failing ones only WAIT). Swing/scalp are installed only if they pass the gate. The coach GGUF is installed only with `--coach`.

- **Speed.** Markets train one per CPU core: all 11 took 6.5 minutes on 22 Dec 2026, against 24.2 one at a time, and every model came out identical.

## Why the market models WAIT

`tools/market_edge_check.py` scores the same unseen-year trades (2021 to 2026) with and without the spread. Run on 22 Dec 2026, 11 markets, average result per trade in units of the amount risked:

| Decisions every | Trades | Before costs | After costs | Pass the gate |
|---|---|---|---|---|
| 15 min (what ships) | 26,814 | +0.031 | -0.101 | 0 of 11 |
| 1 hour | 16,521 | +0.011 | -0.037 | 0 of 11 |
| 4 hours | 4,143 | +0.037 | +0.013 | 1 of 11 |

There is next to nothing to find at 15 minutes and the spread is several times larger, so training longer on these features will not help. The 4-hour average is within chance and leaves out overnight swap. Its one pass (GER40) rests on 187 trades over two years, one of 33 combinations tried, so it is not evidence enough to ship.

That pass was then tried on GER40's earlier years, which the recipe had never touched (`tools/index_4h_test.py`, pass rule fixed first, overnight financing and gaps through the stop charged). It failed: 460 trades over 2014 to 2020 averaged -0.048 (give or take 0.120). Trained on the longer history it lost in 2025 and 2026 too, so the first pass was luck. NAS100 (+0.041, too thin for the gate) and SPX500 (-0.054) also failed, and nearly every trade was a buy: mostly the index's own drift, not a forecast. No paper test was started.

## The strategy library on years it was never picked on

`tools/library_untouched_years.py` runs the library's good results on the years before their own test began, back to 2009 where the archive goes that far. Cells, costs and pass rule were fixed before the first run. Done on 23 Dec 2026, 37 strategy, market and timeframe combinations:

| Result | Combinations |
|---|---|
| Lost money | 29 |
| Too thin, or no better than the market's drift | 6 |
| Passed | 2 |
| Proven (counting every combination tried) | 0 |

- All 9 gold setups on M5 and M15 lost.
- The passes: gold H4 confirmed channel breakout (281 trades, +52.3R, profit factor 1.33) and bitcoin H1 55-candle breakout (+90.6R).
- Each pass was then tried once on a market the library never had, same rules. Both failed: silver -7.3R over 353 trades, ether -326.3R.
- Two more that were trading live also failed: USDJPY H4 channel breakout (+8.3R, profit factor 1.04, too thin) and gold H4 weekly failed break (-23.9R).
- The 20 setups the app still offered that had never been run on older years, mostly because they had too few trades for the first list, came next (`--offered`, list and rules fixed first): 12 lost, 6 were too thin or up in too few years, 2 passed and none is proven. The passes were gold H4 "BOS with the trend" with a runner (119 trades, +25.6R, profit factor 1.41) and bitcoin H1 BOS or CHoCH runner (188 trades, +33.4R). Both then failed on their second market: silver +9.3R but up in only 9 of 18 years and behind the market's drift, ether -54.4R.
- The nine daily setups (`--daily`) had 9 to 21 years of their own test, so no year here is unseen; what was new is the real bid and ask, the pass test and the drift check, over 2010 to 2026. Four passed, all index dip buys, and none passed again on GER40. The strongest is the S&P 500 Connors RSI(2) dip, long only: 133 trades, +21.0R, profit factor 2.19, up in 11 of 15 years, worst run down 3.2R. It clears the bar against zero (t 3.7) but only t 2.1 against the market's own drift, and GER40 made +6.5R, no better than drift. A candidate for a practice account, not proof.
- That run found a replay fault, now fixed: a trade closed by a rule was stamped with its candle's open time, which left out the last night's swap. Only the dip setups and the RSI(2) and VWAP intraday ones close that way; none of the rows above does. Their figures in `strategy_library_results.json` predate the fix.
- GER40's archive is empty from mid 2020 to late 2023, so its rows leave those years out.
- The longest gold runs read structure from the most recent 2,000 candles to finish in time. Compared with full history on H1, 6 of 9 came out identical, 3 differed slightly and no verdict changed.

`emit` writes the rows to `strategy_library_older_years.json`. The app stops offering a row that lost over at least 20 older trades.

## Real yields, the dollar and COT on gold

`tools/macro_test.py`, rules saved before the data was downloaded, run once on 23 Dec 2026 over gold's 2009 to 2026 prices. Each value is used only from when it was published.

| Signal | Trades | Net, % of price | Profit factor | Years up |
|---|---|---|---|---|
| 10-year real yield, 20-day direction | 446 | -32.2 | 0.93 | 8 of 18 |
| Broad dollar, 20-day direction | 344 | -20.4 | 0.95 | 5 of 18 |
| COT, against crowded speculators | 45 | -21.0 | 0.78 | 7 of 18 |

All three failed. As a filter, taking only trades on the real yield's side did not help either gold H4 candidate: kept trades did slightly worse than dropped ones. So `macro_bias` in the AI decision should stay empty. Not tested: news surprises, which need the forecasts as they stood before each release, and other horizons, which would be further tries.

## Local Dataset Verification (No GPU)

```bash
python3 tools/kaggle/train_english_coach.py --dry-run-dataset
```
