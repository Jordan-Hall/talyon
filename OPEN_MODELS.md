# Talyon Open Trading AI — Models, Weights, Training Code & Benchmarks

> **Risk & AI Honesty Notice:** Trading involves substantial risk of loss; you can lose all funds in an account. Simulated, backtested, and out-of-sample benchmark results **never guarantee future profit**. AI models can make mistakes, misread regimes, or fail under extreme liquidity shocks. Everything here is provided for software, research, and educational use strictly **at your own risk** — always inspect the code, run the zero-leakage audits, and verify every result yourself.

---

## What Is Open-Sourced Here

Everything from raw feature engineering and training pipelines to pure-Rust SIMD inference (`crates/talyon-ai`), zero-leakage benchmarks (`tools/tradebench/`), and cross-platform model exports (`.safetensors`, `.gguf` v3, `.onnx`, WASM `.json`):

1. **Standalone Zero-Bloat Pure-Rust AI Crate — `crates/talyon-ai/`**
   - Only `serde` + `serde_json` dependencies — compiles to Native Desktop/Server, Android JNI, iOS FFI, and Browser WASM (`wasm32-unknown-unknown`) in seconds.
   - Modules: `nexus_kernel` (Dory 2.0 Gated DeltaProduct + DeepSeek Engram + ChebyKAN + Oblivious GBDT + Sign-Equivariance), `nexus_fast` (zero-allocation `f32` SIMD kernel), `nexus_exit` (Bellman dynamic early-exit & micro-account lot sizer), `portfolio_risk` (quadratic correlated heat solver + self-healing `LiveDriftGuard`), `non_decision_ai` (5 specialists: `MacroRegime`, `TiltGuard AI`, `TailRisk`, `ExecCost`, `NewsPulse v2`), and `trade_lm` (Subword BPE + Per-Row INT8 + `O(T)` KV-cache local LLM).

2. **All Training Pipelines (100% From Scratch — Zero Paid CME/COMEX Data)**
   - `tools/train_nexus_v8_10markets.py` — 10-market strictly causal walk-forward (`years < yr` only) 3-family teacher + 2×-cost whipsaw-aware focal distillation into 3,898-param `Nexus-Nano` students.
   - `tools/distill_nexus_nano.py` — Teacher → Student KL + QLIKE distillation (`3.71×` smaller, `12.06 µs/bar`).
   - `tools/train_nexus_router.py` — Unified sparse `Nexus-MoE` meta-router (`470 params`, `91.5%` top-1 expert accuracy, `99.7%` hazard abstain recall).
   - `tools/train_non_decision_ai.py` — 5 non-decision specialists trained on 20 years of official FRED macro history (`VIXCLS`, `T10Y2Y`, `DGS10`, `DGS2`, `FEDFUNDS`, `UNRATE`, `BAMLH0A0HYM2`) + contrast-clause `NewsPulse v2`.
   - `tools/train_trade_lm_v8.py` — Randomized-number zero-leakage financial reasoning LLM (`TradeLM INT8 BPE`, ~`2 MB` GGUF v3, CPU-native `>500 tok/s`).

3. **Open Cross-Platform Model Weights (Never Locked to One OS)**
   Run one command to export every model into universal open formats with round-trip header verification:
   ```bash
   python tools/export_open_formats.py
   ```
   Outputs to `build/open_formats/`:
   - **`.safetensors`** — zero-pickle fine-tuning in PyTorch, Hugging Face, and Rust `candle` (Windows / macOS / Linux).
   - **`.gguf` (v3)** — single-file quantized deployment with embedded BPE vocab & merges (Windows / macOS Metal / Linux / Android / iOS).
   - **`.onnx`** — optional accelerator export (DirectML / CoreML / NNAPI / WebGPU).
   - **`web/public/models/`** — compact zero-dependency JSON weights for pure-Rust `talyon-ai` WASM & Mobile.

4. **Verify Everything Yourself (Zero-Leakage Benchmarks & Bit-Exact Parity)**
   ```bash
   # 1. Verify 20/20 unit tests + bit-exact Rust <-> PyTorch INT8 parity (<1s)
   cargo test -p talyon-ai

   # 2. Verify Browser WASM build (0 errors, 0 warnings)
   cargo check -p talyon-ai --target wasm32-unknown-unknown

   # 3. Measure exact P50/P95/P99 pure-Rust latency, TTFT, and tokens/sec
   cargo run --release -p talyon-core --example nexus_bench

   # 4. Compute Cloud API unit economics ($/1M tokens & $/1M trading decisions)
   python tools/tradebench/cloud_costing.py

   # 5. Run Talyon-TradeBench v1.0 (2021-2026 strictly unseen walk-forward, 1x & 2x spreads)
   python tools/tradebench/suite.py

   # 6. Run Account-Tier Capital Survival ($100 / $500 / $5,000 / $10,000)
   python tools/tradebench/account_tier_bench.py

   # 7. Run 150-Trade Multi-Asset Blind Gauntlet + Leakage & Dummy-Baseline Audit
   python tools/tradebench/gauntlet_150.py
   python tools/tradebench/eval_talyon_150.py
   python tools/tradebench/score_gauntlet_150.py
   python tools/tradebench/audit_leakage.py
   ```
