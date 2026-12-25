# Talyon v9 Open Trading AI — Social Media Launch Kit & Benchmarks Summary

> **Mandatory Risk & AI Honesty Disclaimer (include on every post, thread, and graphic):**
> *Trading carries substantial risk of loss; you can lose all funds in your account. Simulated, backtested, and out-of-sample past results never guarantee future profit. Any AI model can make mistakes, hallucinate, or fail during regime shifts. Use strictly at your own risk — inspect our open weights, code, and zero-leakage benchmarks yourself before making any decision.*

---

## X / Twitter Launch Thread (Copy-Paste Ready)

**1/6 — The Hook (Golden Zone Breakthrough)**
We trained our own open-weight trading AI stack (**Talyon v9**) from scratch — pure Rust (`talyon-ai`), zero cloud API required, `~3.5 MB` GGUF, `14.6 ms` end-to-end — and tested it blindly against 6 Google Gemini models & Claude Opus 5.5 on unseen 2021–2026 markets.

With **zero speed bonus** (Pure Trading & Reasoning Quality only), **Talyon v9 hit #1 overall (`83.9`) DEEP INSIDE THE GOLDEN ZONE**:
- **150-Trade Blind Gauntlet:** **`+27.89R`** (`#1` vs Gemini 4 Neon `+20.30R`, Orchestrator Neon `+19.95R`, Claude Opus `+9.57R`)
- **Blind Entries (Locked 2024–2026 Holdout):** **`+8.58R` (1×) | `+8.08R` (2× spreads)** — **BOTH Longs (`+4.88R`) & Shorts (`+3.70R`) positive!**
- **6-Year Bar-by-Bar Blind Walk-Forward (300 unseen bars):** **`+13.93R` (1×) | `+12.41R` (2×) | `PF 1.28`** — **2.4× higher 1× R and 3.1× higher 2× R than Google Gemini 4 Neon (`+5.84R / +4.04R`)!**

*(Not financial advice; past/simulated OOS results never guarantee future profit — use strictly at your own risk.)*

**2/6 — Why Cost Kills Small Accounts on Frontier Cloud LLMs**
We replayed every model across `$100`, `$500`, `$5,000`, and `$10,000` accounts using real `0.01` broker min-lot rules & 50k scans/yr:
- **Talyon Owned v9 (`$0` local / `$0.10 per 1M` hosted):** **`+62.7%`** (`$100`) | **`+33.1%`** (`$500`) | **`+30.9%`** (`$5k`) | **`+31.3%`** (`$10k`) — **`#1` on ALL 4 tiers!**
- **Google Gemini 4 Neon (`$1,950 / 1M`):** `+36.8%` gross → **`-60.7%` net** on `$100` (and **`-100%` wiped** over 6 years on `$100` & `$500`!)
- **Claude Opus 5.5 (`$9,750 / 1M`):** `+19.6%` gross → **`-100.0%` wiped** on `$100`!

**3/6 — Zero Leakage, Zero Cherry-Picking, Zero Rigged Scoring**
How we kept Talyon-TradeBench honest:
- Strict expanding walk-forward (`years < test_year` only) with purged validation gap (`gap >= horizon`).
- `2024–2026` kept as a **locked untouched holdout** for our 9-cell synergy matrix (`M0–M8`), proving why `M7_reg_vol` (Hurst/Vol-Squeeze/Wick/Session + Free-OHLCV Volume) won while raw `BOS` structure (`-72.8R`) and sparse calendar inputs (`-85.5R`) overfit!
- Exact **Sign-Symmetric KL-RL** (`0.5 * (orig + vertical mirror)`) — mathematically prevents bull-market drift cheating.
- Private ground-truth keys quarantined outside the repo during every blind cloud LLM eval.

**4/6 — Pure-Rust Systems Performance & Cloud Hosting Unit Economics**
Measured on **1 CPU core (zero GPU required)**:
- **Nexus-Nano (System 1):** `12–25.6 µs` P50 | `40.8 µs` P99 | `0` hot-path heap allocs → `$0` local or **`$0.10 / 1M` decisions** hosted (raw compute `$0.00089 / 1M`).
- **TradeLM v9.1 INT8 (`CTX=256`, `2.06M` params, `2.3 MB` GGUF):** `272–720 tok/s` | `8.1 ms` TTFT | `100%` review controller & `90%` (`18/20`) unseen free-form financial/safety traps → `$0` local or **`$0.05 in / $0.15 out` per 1M tokens** hosted.

**5/6 — 100% Open Weights, Open Dataset & Live Benchmarks**
Don't trust screenshots — audit the weights, datasets, and zero-leakage code yourself:
- **Hugging Face Org (Safetensors · GGUF v3 · Opset-17 ONNX):** https://huggingface.co/talyon/Talyon-Open-Trading-Models
- **Open Zero-Leakage Dataset (`5,000` traces):** https://huggingface.co/datasets/talyon/Talyon-TradeLM-Open-Dataset
- **Live Interactive Benchmarks:** https://talyontrading.com/benchmarks

**6/6 — Full Legal & AI Risk Reminder**
Trading carries substantial risk of loss; you can lose all funds in your account. Simulated, backtested, and out-of-sample past results never guarantee future profit. AI can fail, hallucinate, or break during regime shifts. Use strictly at your own risk and always verify every number independently.
