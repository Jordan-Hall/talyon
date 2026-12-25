# Talyon-TradeBench v1.0 — Public Launch & Social Media Kit (Peer-Reviewed)

> **Mandatory Risk & AI Honesty Notice (include on every post):**
> Trading financial markets carries substantial risk of loss. Simulated, backtested, or out-of-sample benchmark results **never** guarantee future trading profit. Any AI model can make mistakes or fail during market regime shifts, flash crashes, or rollover liquidity gaps. Use strictly at your own risk and always verify all code, weights, and results yourself.

---

## Live Public Links (All Open Source)
- **Standalone Benchmark Repo (SWE-bench / BIG-bench style):** `https://github.com/Jordan-Hall/talyon-tradebench` (`v1.0.0`)
- **Hugging Face Benchmark Dataset:** `https://huggingface.co/datasets/talyon/Talyon-TradeBench-v1.0`
- **Hugging Face Open Weights (`.safetensors`, `.gguf` v3, `.onnx` IR-9):** `https://huggingface.co/talyon/Talyon-Open-Trading-Models`
- **Hugging Face Open Training Dataset (`5,000` traces + 30-Yr manifest):** `https://huggingface.co/datasets/talyon/Talyon-TradeLM-Open-Dataset`
- **Interactive Web Benchmarks:** `https://talyontrading.com/benchmarks`

---

## X / Twitter Launch Thread (Brutally Honest, Zero Hype)

**Tweet 1 (Hook):**
Most "AI trading benchmarks" are rigged marketing screenshots.
So we built **Talyon-TradeBench v1.0** — an open, SWE-bench / BIG-bench style, zero-leakage trading AI benchmark — and put it through **3 rounds of ruthless independent peer review** until every flaw was fixed.

And yes: we publish **every track where our own model loses** too.

Here's what actually happened across 6 tracks, 873M+ real ticks, 6 Google Gemini models, Qwen3 4B, HistGBDT, and our tiny local edge models 🧵👇

**Tweet 2 (What Makes v1.0 Real):**
Every single track enforces:
- Purged expanding walk-forward (`open[i+1]` fills + real overnight gap-through-stop slippage)
- 100% weekend + calendar-day PnL conservation (`assert err < 1e-5`)
- Exact Bid/Ask fills + 17:00 EST Overnight Swaps (Wed 3×) + Hard 50% Stop-Out (`DEAD = DEAD`, zero rebound!)
- Symmetric `Margin Guard OFF` vs `ON` tested identically on EVERY model
- Zero speed/cost bonus in quality scores (`0.0R = 0.0 pts`)
- Canary-tagged blind packs + password-sealed anti-crawler keys + 28/28 SHA-256 manifest

**Tweet 3 (Where Every Model Wins — AND Where Talyon Loses):**
No single AI wins everything:
- **Track 1A (30-Yr Daily Macro, 45 markets):** `HistGBDT` wins (`+149.55R` OOS / `+170.28R` Locked). Our 5.5K MLP (`+76.06R`) loses to trees here.
- **Track 1B (873.7M Real FX Ticks H1):** EVERY active neural/GBDT/classical rule loses net of real spreads (`Talyon -120.31R`, `HistGBDT -103.14R`, `Always BUY -1,447R`).
- **Track 2 (Synchronized Nov 2026 All-Tick, 21 markets / 110.3M ticks):** On full tape, `Talyon Standalone` is the ONLY positive model (`core_8 +23.15R` / `+3.68R` at 2×; `all_21 +4.44R`), while losing `-18.71R` on strictly unseen exotics/altcoins. On the 63-item snapshot pack, **`Google Gemini Helium` (#1 AI, `+2.32R`)** beats Talyon (`-2.26R`) & `Qwen3 4B` (`-4.65R`).

**Tweet 4 (Blind Gauntlet + Retail Margin Reality Check):**
- **Track 3 (200-Trade Shuffled Blind Gauntlet + 24 Vendor-Neutral Traps):**
  - Quant Score (`0.0R = 0 pts`): **`Talyon v9.2` #1 (`29.5`, `+3.36R` total, `+14.62R` 1× / `+13.51R` 2× entries, `$0`, `14.7ms`)** — only positive model on 200-trade R!
  - Agentic Reasoning Score: **All 6 Google Gemini models tie #1 (`100.0`)** vs our 2M edge TradeLM (`70.0`).
- **Track 6 (Real Broker Modes — Raw ECN vs Retail Margin vs 3× Flash-Crash Stress):**
  - With `Margin Guard OFF`, almost EVERY model fails (`MC_DQ`) on `$500` retail margin.
  - With symmetric `Margin Guard ON`, **all 7 AI models hit `0` margin calls (`PASS`)** — and **`Gemini 4 Carbon`** leads gross ROI across Modes A/B/C before API cost (`+8.1% / +7.5% / +3.8%` on `$5k`).

**Tweet 5 (Cost vs Reality + Open Release):**
Even when frontier cloud LLMs win on reasoning, 50k–1M live bar scans cost `$12–$488/yr` per trader (wiping out `$100–$500` micro accounts), while Talyon's pure-Rust edge stack runs in **`12 µs/bar` & `720 tok/s` locally at `$0`**.

We're open-sourcing **everything** today — benchmark repo, frozen LLM submissions, open weights (`.safetensors`, `.gguf` v3, `.onnx` IR-9), and training traces:
- GitHub: https://github.com/Jordan-Hall/talyon-tradebench
- HF Benchmark: https://huggingface.co/datasets/talyon/Talyon-TradeBench-v1.0
- HF Weights: https://huggingface.co/talyon/Talyon-Open-Trading-Models
- Live interactive dashboard: https://talyontrading.com/benchmarks

Next up: **Nexus v10** (day-of-week + session/rollover features + sequence encoder + hybrid tree/neural utility distillation) tested straight against this locked v1.0 scoreboard!

*(Disclaimer: Trading carries substantial risk of loss. Past, simulated, or out-of-sample benchmark results never guarantee future profit. AI can fail during regime shifts. Use at your own risk and verify everything independently.)*
