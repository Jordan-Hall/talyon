# Talyon-TradeBench v1.0 — Frontier-Lab Launch Content & Social Media Pack

**Style Guide:** Written in the calm, technical, evidence-first research release voice used by OpenAI, Anthropic, Google DeepMind, and SWE-bench — zero hype, exact reproducible numbers, explicit disclosure of limitations and tracks where our own model loses, and mandatory risk & AI honesty disclaimers on every post.

---

## Live Links (Verified & Public)

- **Interactive Benchmark Site (Standalone):** `https://jordan-hall.github.io/talyon-tradebench/`
- **Standalone GitHub Repo (`v1.0.0`, 116 files, all submissions):** `https://github.com/Jordan-Hall/talyon-tradebench`
- **Hugging Face Benchmark Dataset (all submissions + canary packs):** `https://huggingface.co/datasets/talyon/Talyon-TradeBench-v1.0`
- **Hugging Face Open Weights (`.safetensors`, `.gguf` v3, `.onnx` IR-9):** `https://huggingface.co/talyon/Talyon-Open-Trading-Models`
- **Hugging Face Open Training Dataset (`5,000` traces + 30-Yr manifest):** `https://huggingface.co/datasets/talyon/Talyon-TradeLM-Open-Dataset`
- **Talyon App Benchmarks Portal:** `https://talyontrading.com/benchmarks`

## Launch Visual Assets (`docs/releases/social_cards/`)

### Widescreen `1600×900` Cards (X / Twitter, Blog, LinkedIn Banner)
1. **`01_tradebench_v1_hero.png`** — Introducing Talyon-TradeBench v1.0 (6-Track Cross-Model Leadership Matrix, including where Talyon loses)
2. **`02_quant_vs_agentic_golden_zone.png`** — Track 3 Split: Quant Alpha vs Agentic English Reasoning + The Golden Zone (ONE unified Talyon entry)
3. **`03_live_nov2026_all_tick.png`** — Track 2: 110.3M Synchronized Nov 2026 Real Ticks (21 Markets, 13 Unseen, Exact Bid/Ask Execution)
4. **`04_real_broker_margin_guard.png`** — Track 6: Real Retail Broker Stress (Raw ECN vs Standard Retail Margin vs 3× Flash-Crash, Guard OFF vs ON)

### Square `1200×1200` Keynote Carousel Cards (`facebook_carousel/` — Best for Facebook, Instagram, LinkedIn & X Mobile!)
1. **`facebook_carousel/fb_01_cover.png`** — Keynote Cover (*984M+ Real Ticks · 13+ Models · DEAD=DEAD · 0.00e+00 Leakage*)
2. **`facebook_carousel/fb_02_quant_vs_llm.png`** — Big Visual Bar Chart: Talyon v9.2 (`+14.62R` blind entries at `$0`) vs. 6 Frontier Google Gemini LLMs
3. **`facebook_carousel/fb_03_golden_zone.png`** — Large-Format Glowing "Golden Zone" Cost vs. Quant Quality Frontier (ONE unified Talyon orb)
4. **`facebook_carousel/fb_04_live_ticks.png`** — 110.3M Synchronized Nov 2026 Real Ticks (Core-8 `+23.15R` vs. Buy&Hold/EMA-20/RSI-14 + honest Unseen-13 disclosure)
5. **`facebook_carousel/fb_05_margin_guard_and_honesty.png`** — Real Retail Broker Margin Guard OFF (`6/7 FAIL`) vs. ON (`7/7 PASS`) + "Where Talyon v9.2 Still Loses"

---

## 0. Facebook Launch Post (Attach All 5 Square `1200×1200` Cards in `facebook_carousel/`!)

**We just open-sourced Talyon-TradeBench v1.0 — and we're showing the exact spots where our own trading AI wins AND where it still loses.**

Almost every "AI trading result" you see online is a cherry-picked screenshot with fake spreads, zero overnight swaps, and zero margin-call protection.

So we built a completely open, peer-reviewed trading AI benchmark — modeled on SWE-bench and BIG-bench — tested across **984+ million real market ticks**, **real broker Bid/Ask spreads**, **overnight swaps (including Wednesday 3× rollover)**, and **permanent 50% hard stop-outs (`DEAD = DEAD`)**.

Before publishing, two independent AI reviewers audited every script and weight file across **3 rounds** — rejecting Rounds 1 and 2 until every single flaw was fixed.

Swipe through the 5 graphics above to see the real numbers:
✅ **Slide 2 (Blind Trading Entries):** On 120 shuffled unseen markets (tickers & dates stripped), our tiny `$0` local Talyon v9.2 model scored **`+14.62R`** (`+13.51R` even at 2× spreads, `14.7ms/item`), beating all 6 Google Gemini models on blind quant entries — while frontier Gemini models swept English reasoning traps (`100/100` vs. our 2M edge TradeLM at `70/100`).
✅ **Slide 3 (The Golden Zone):** Running a frontier cloud LLM 50,000 times/year costs `$12–$98+` per trader — enough to wipe out a `$100–$500` retail account in API bills alone. Talyon runs locally in pure Rust at **`12 µs/bar` (`$0` API)**.
✅ **Slide 4 (110.3M Synchronized Live Ticks, Nov 2026):** On real post-cutoff Bid/Ask ticks across 21 global markets, our 22 KB standalone model was the only positive strategy on Core-8 (**`+23.15R` 1× / `+3.68R` 2×**) and All-21 (`+4.44R`) — while openly losing `-18.71R` on strictly unseen FX exotics & altcoins.
✅ **Slide 5 (Real Retail Margin Stress + Full Honesty):** Without a pre-trade Margin Guard, **6 out of 7 AI models hit Margin Calls** on a `$500` retail account. With symmetric Margin Guard turned ON, **all 7 AI models passed with 0 Margin Calls** (`Google Gemini 4 Carbon` led gross ROI before API fees; Talyon passed at `$0` API). And on 30-year Daily Macro, out-of-the-box `HistGBDT` (`+149.6R`) still beats our 5.5K MLP (`+76.1R`) — which is exactly what we're fixing next in v10!

Everything — benchmark code, all model submissions, open weights (`.safetensors`, `.gguf` v3, `.onnx`), and peer-review logs — is 100% free & MIT open source:
🌐 Live Benchmark Leaderboard: https://jordan-hall.github.io/talyon-tradebench/
💻 GitHub (submit your own model via PR): https://github.com/Jordan-Hall/talyon-tradebench
🤗 Hugging Face Benchmark & Open Weights: https://huggingface.co/talyon
📊 Talyon Benchmarks Portal: https://talyontrading.com/benchmarks

*(Mandatory Risk & AI Disclaimer: Trading financial markets carries substantial risk of loss. Simulated, backtested, or out-of-sample benchmark results never guarantee future trading profit. Any AI model can make mistakes or fail during market regime shifts, flash crashes, or rollover liquidity gaps. Use strictly at your own risk and always verify all code, weights, and metrics yourself.)*

---

## 1. X / Twitter Launch Thread (6 Posts — Copy & Paste Ready)

### Post 1 (Attach `01_tradebench_v1_hero.png`)
Introducing **Talyon-TradeBench v1.0** — an open, peer-reviewed, zero-leakage benchmark for evaluating specialized trading AI models, classical ML baselines, and frontier LLMs.

Most AI trading benchmarks are cherry-picked screenshots. We built a SWE-bench-style suite across 6 tracks, ran it through 3 rounds of independent adversarial peer review, and published **every track where our own model wins AND every track where it loses**.

Live leaderboard & open repos:
Site: https://jordan-hall.github.io/talyon-tradebench/
GitHub: https://github.com/Jordan-Hall/talyon-tradebench
HF: https://huggingface.co/datasets/talyon/Talyon-TradeBench-v1.0

Here is what the data actually shows 🧵

### Post 2 (Methodology & Peer Review — No Image Needed)
Before releasing v1.0, two independent reviewers audited every line of code, statistical test, and open-weight binary across 3 rounds — rejecting Rounds 1 & 2 until every P0/P1 flaw was fixed:

• Strict `open[i+1]` execution + unclipped overnight gap-through-stop fills
• 100% weekend & calendar-day PnL conservation (`assert err < 1e-5`, 0 sign mismatches)
• Exact Bid/Ask fills + 17:00 EST overnight swaps (Wed 3×) + hard 50% stop-out (`DEAD = DEAD`)
• Symmetric `Margin Guard OFF` vs `ON` tested identically on every model
• Zero speed/cost bonus in quality scores (`0.0R = 0.0 pts`)
• 28/28 SHA-256 manifest + canary-tagged packs + anti-crawler sealed keys

### Post 3 (Attach `02_quant_vs_agentic_golden_zone.png`)
**Finding 1 — Quant Alpha vs. Agentic Reasoning Split (Track 3: 224 Shuffled Blind Items)**

When we strip latency/cost bonuses and score Quant Trading (`0.0R = 0 pts`) separately from Agentic Risk/Reasoning:
• **Quant #1:** Talyon v9.2 (`29.5` pts · `+3.36R` 200-trade total · `+14.62R` 1× / `+13.51R` 2× entries · `$0` local · `14.7 ms/item`) — the only positive model overall.
• **Agentic #1:** All 6 Google Gemini models tie at **`100.0`** vs. our 2M-param edge TradeLM at **`70.0`**.

Small specialized models lead blind quantitative execution at `$0`; 100B+ frontier LLMs dominate zero-shot English prose reasoning.

### Post 4 (Attach `03_live_nov2026_all_tick.png`)
**Finding 2 — 110.3M Synchronized Post-Cutoff Real Ticks (Track 2: Nov 1–13, 2026 · 21 Markets, 13 Unseen)**

Exact Mid features + Bid/Ask fills, zero look-ahead spreads:
• **Full continuous tape:** Talyon Standalone Edge (22 KB, zero wrapper) is the only positive strategy on Core-8 (**`+23.15R` 1× / `+3.68R` 2×**, Sharpe `+3.66`) and All-21 (**`+4.44R`**, `995` trades, `p <= 0.0065` vs Buy&Hold `-588R` & EMA-20 `-309R`) — while openly losing **`-18.71R`** on strictly unseen FX exotics & altcoins.
• **63-item blind snapshot pack:** **`Google Gemini Helium`** leads AI models (`+2.32R` 1× / `+1.29R` 2×), beating Talyon (`-2.26R`) & local `Qwen3 4B` (`-4.65R`).

### Post 5 (Attach `04_real_broker_margin_guard.png`)
**Finding 3 — Real Retail Broker Execution & Hard Stop-Outs (Track 6)**

We replayed 6 years of unseen signals through empirical live broker spreads (`med` & `P90`), overnight swaps (Wed 3×), ESMA leverage caps, and permanent 50% stop-out (`DEAD = DEAD`):
• **Margin Guard OFF:** Almost every model — Talyon and frontier Gemini alike — fails (`MC_DQ`) on `$500` retail margin.
• **Symmetric Margin Guard ON:** All 7 AI models drop to **`0` margin calls (`PASS`)**. **`Google Gemini 4 Carbon`** leads gross ROI across Modes A/B/C (`+8.1% / +7.5% / +3.8%` on `$5k`) before API fees; Talyon passes Modes A/B (`+4.9% / +1.8%`) at `$0` API cost.

And on **Track 1A (30-Yr Daily Macro, 45 markets)**, out-of-the-box **`HistGBDT`** (`+149.55R` OOS / `+170.28R` Locked) beats our 5.5K MLP (`+76.06R`). On **Track 1B (873.7M Real FX Ticks)**, every active model loses net 1× spread.

### Post 6 (Open Source Release + v10 Roadmap + Mandatory Disclaimer)
Everything is open-source today — all 116 benchmark files, every frozen model submission (Talyon, 6 Google Gemini models, local Qwen3 4B), open weights (`.safetensors`, `.gguf` v3 `0.00e+00`, `.onnx` IR-9), and 5,000 training traces. Submit your own model via PR:

• Leaderboard: https://jordan-hall.github.io/talyon-tradebench/
• GitHub: https://github.com/Jordan-Hall/talyon-tradebench
• HF Weights: https://huggingface.co/talyon/Talyon-Open-Trading-Models
• HF Dataset: https://huggingface.co/datasets/talyon/Talyon-TradeBench-v1.0

Next: using this frozen v1.0 scoreboard to benchmark **Nexus v10** (day-of-week + session/rollover features + 8-bar sequence encoder + hybrid tree/neural utility distillation).

*Risk & AI Notice: Trading carries substantial risk of loss. Past, simulated, or out-of-sample benchmark results never guarantee future profit. AI models can fail during regime shifts. Use at your own risk and verify all code and weights independently.*

---

## 2. LinkedIn Launch Post (Institutional Quant & Engineering Audience)

*(Attach `01_tradebench_v1_hero.png` and `02_quant_vs_agentic_golden_zone.png` as a carousel)*

**We just open-sourced Talyon-TradeBench v1.0 — a peer-reviewed, zero-leakage benchmark for Trading AI models and Frontier LLMs.**

One of the biggest credibility gaps in financial AI is evaluation rigor: overlapping trade windows, same-bar close fills, missing overnight swaps, silent margin-call rebounds, and benchmarks designed to make the author's own model win every row.

To fix that, we built **Talyon-TradeBench v1.0** in the SWE-bench / BIG-bench mold and ran it through **three rounds of independent adversarial peer review** (rejecting Rounds 1 and 2 until every P0/P1 methodological, PnL-conservation, order-book, and open-weight parity flaw was resolved).

**What's inside the 6 strictly separated tracks:**
1. **Track 1A — 30-Year Global Daily Macro (`45` markets, `1996–2026`):** Purged next-bar-open fills + gap-through-stop slippage. Out-of-the-box `HistGBDT` (`+149.55R` OOS / `+170.28R` Locked) clearly beats our 5.5K standalone edge MLP (`+76.06R`).
2. **Track 1B — 8-Year Real Bid/Ask FX Ticks (`873.7M` raw ticks):** Every active neural, GBDT, and classical model loses net 1× spread without session/rollover filtering (`Talyon -120.31R`, `HistGBDT -103.14R`, `Always BUY -1,447R`).
3. **Track 2 — Synchronized Nov 2026 Post-Cutoff Real Ticks (`21` markets, `13` strictly unseen, `110.3M` ticks):** Mid features + exact Bid/Ask fills. Talyon Standalone (22 KB) is the only positive model on full-tape Core-8 (`+23.15R` 1× / `+3.68R` 2×) and All-21 (`+4.44R`), while losing `-18.71R` on unseen exotics; `Google Gemini Helium` leads the 63-item blind snapshot pack (`+2.32R`).
4. **Track 3 — 224-Item Shuffled Blind Gauntlet (`0.0R = 0 pts`, zero speed bonus):** Talyon v9.2 leads Quant Trading Score (`29.5`, `+3.36R` 200T R, `+14.62R` entries, `$0`, `14.7ms`); all 6 Google Gemini models tie `#1` on Agentic English Reasoning (`100.0` vs. Talyon `70.0`).
5. **Track 4 — 6-Year Blind Walk-Forward (`300` unseen bars):** Talyon Master RL leads Net R (`+14.55R` 1× / `+11.95R` 2×); `Google Gemini 4 Carbon` leads Profit Factor (`1.68`) and yearly consistency (`5/6` yrs).
6. **Track 6 — Symmetric Real-Broker Account Modes (Raw ECN vs. Retail Margin vs. 3× Flash-Crash):** With `Margin Guard OFF`, almost every model fails (`MC_DQ`) on `$500` retail margin; with symmetric `Margin Guard ON`, all 7 AI models drop to `0` margin calls (`PASS`).

All 116 benchmark files, frozen model submissions (including all Talyon, Gemini, and Qwen3 4B predictions), verified open weights (`.safetensors`, `.gguf` v3, `.onnx` IR-9), and full peer-review transcripts are MIT-licensed and live today:
- Interactive Leaderboard: https://jordan-hall.github.io/talyon-tradebench/
- GitHub Repo (submit your model via PR): https://github.com/Jordan-Hall/talyon-tradebench
- Hugging Face Benchmark: https://huggingface.co/datasets/talyon/Talyon-TradeBench-v1.0
- Hugging Face Open Weights: https://huggingface.co/talyon/Talyon-Open-Trading-Models

*Disclaimer: Trading financial markets carries substantial risk of loss. Simulated, backtested, or out-of-sample benchmark results never guarantee future trading profit. Any AI model can fail during market regime shifts or liquidity gaps. Use strictly at your own risk and independently verify all code, weights, and metrics.*

---

## 3. Hacker News ("Show HN") & Reddit (`r/algotrading`, `r/LocalLLaMA`, `r/MachineLearning`) Post

**Title:** `Show HN: Talyon-TradeBench v1.0 – Open, Peer-Reviewed, Zero-Leakage Trading AI Benchmark`

**Body:**
We built and open-sourced **Talyon-TradeBench v1.0**, a standalone SWE-bench / BIG-bench-style benchmark evaluating small local trading neural models, classical ML baselines (`HistGBDT`, `Logistic`, `EMA-20`, `RSI-14`), local open-weight `Qwen3 4B`, and 6 frontier Google Gemini models across 6 separated financial tracks.

- Live leaderboard: https://jordan-hall.github.io/talyon-tradebench/
- Standalone GitHub repo (MIT, 116 files, PR-submittable): https://github.com/Jordan-Hall/talyon-tradebench
- Hugging Face Dataset & Open Weights (`.safetensors` / `.gguf` v3 / `.onnx` IR-9): https://huggingface.co/datasets/talyon/Talyon-TradeBench-v1.0

**Why we built it (and what broke during 3 rounds of peer review):**
Before releasing v1.0, we ran adversarial audits that caught real flaws we fixed before shipping:
1. Standalone distillation abstention collapse (`0–4` trades looking statistically significant vs negative baselines)
2. Weekend-day P&L drop in daily Sharpe/Bootstrap arrays (now enforced via `assert abs(ds_arr.sum() - r1_arr.sum()) < 1e-5`, 0 sign mismatches across 66 strategy records)
3. Wrong-side-of-book Bid/Ask TP triggering (`high_ask` vs `high_bid`) and asymmetric margin guards
4. Cross-platform ONNX IR version incompatibility (`ir_version=14` downgraded to universal `ir_version=9`, Opset 17; `verify_open_weights.py --strict` passes with `0.00e+00` GGUF diff and `<= 1.19e-6` ONNXRuntime diff).

**Honest findings (including where our own model loses):**
- On **Track 1A (30-Yr Daily Macro, 45 markets)**, out-of-the-box `HistGBDT` (`+149.55R` OOS / `+170.28R` locked 2024–2026) beats our 5.5K standalone edge MLP (`+76.06R`).
- On **Track 1B (873.7M Real FX Ticks H1)**, *every* active neural, GBDT, and classical model is negative net 1× spread (`Talyon -120.31R`, `HistGBDT -103.14R`, `Always BUY -1,447R`).
- On **Track 2 (110.3M Synchronized Nov 2026 Real Ticks, 21 markets / 13 unseen)**, our 22 KB standalone edge model is the only positive strategy on full-tape Core-8 (`+23.15R` 1× / `+3.68R` 2×) and All-21 (`+4.44R`), but loses `-18.71R` on strictly unseen exotics/altcoins, and `Gemini Helium` (`+2.32R`) beats it on the 63-item blind snapshot pack.
- On **Track 3 (224 Shuffled Blind Items, `0.0R = 0 pts`, zero speed bonus)**, Talyon v9.2 leads Quant Trading Score (`29.5`, `+14.62R` entries, `$0`, `14.7ms`), while all 6 Google Gemini models tie `100.0` vs our 2M edge TradeLM (`70.0`) on English reasoning traps.
- On **Track 6 (Real Broker Modes + Swaps + Hard 50% Stop-Out `DEAD = DEAD`)**, almost every model fails (`MC_DQ`) on `$500` retail margin without a pre-trade Margin Guard, and all 7 AI models pass (`0` margin calls) when tested symmetrically with Margin Guard ON.

To prevent passive LLM web-crawler contamination while staying 100% locally reproducible, blind packs include a canary GUID and evaluation keys are sealed in `keys/eval_keys_canary.zip` (password documented in `README.md`, GPQA/BIG-bench convention). PRs adding GPT, Claude, DeepSeek, Llama, or custom quant models are welcome.

*Disclaimer: Trading carries substantial risk of loss. Simulated, backtested, or out-of-sample benchmark results never guarantee future trading profit. AI can fail during regime shifts. Use at your own risk and verify everything independently.*
