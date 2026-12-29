#!/usr/bin/env python3
"""Publish Talyon's Open-Source Trading AI Weights (Safetensors + GGUF v3 + ONNX) & Zero-Leakage
Training Dataset to the official Hugging Face Organization: https://huggingface.co/talyon

Requires `huggingface_hub` and an active write token (`~/.cache/huggingface/token` or `HF_TOKEN`).
Creates / updates:
  1. `talyon/Talyon-Open-Trading-Models`  (Safetensors + GGUF v3 + ONNX + Model Card README)
  2. `talyon/Talyon-TradeLM-Open-Dataset` (Zero-leakage randomized-number JSONL + Dataset Card)
"""
from __future__ import annotations

import json
import pathlib
import sys
import time

ROOT = pathlib.Path(__file__).resolve().parents[1]
OPEN_FMT_DIR = ROOT / "build" / "open_formats"
OPEN_DS_DIR = ROOT / "build" / "open_dataset"


MODEL_CARD = """---
license: mit
tags:
  - finance
  - trading
  - quant
  - edge-ai
  - gguf
  - safetensors
  - onnx
  - rust
  - wasm
---

# Talyon Open Trading AI Models (Safetensors · GGUF v3 · ONNX)

Open-weight, from-scratch financial AI models trained strictly with **zero future leakage** (`years < test_year` rolling walk-forward folds and randomized-number unseen-ticker evaluation) and engineered for microsecond edge execution in pure Rust (`crates/talyon-ai`), browser WebAssembly, Android/iOS, or cloud CPU hosting.

## Included Open Formats
- **`.safetensors`** — Zero-pickle tensor format for PyTorch, Candle, and community fine-tuning.
- **`.gguf` (v3)** — Universal single-file quantized format with embedded BPE vocab and `talyon.*` metadata.
- **`.onnx` (Opset 17)** — Spec-verified ONNX graphs for DirectML, CoreML, NNAPI, TensorRT, and WebGPU.

## Model Family
1. **Talyon Nexus-Nano (System 1 Decision AI):** Distilled ChebyKAN + Temporal GDP + Engram + Oblivious GBDT + Sign-Equivariant (`BUY <-> SELL` exact symmetry) decision specialist (`~19 KB` GGUF, `12–25 µs` on 1 CPU core, `$0` local or `~$0.10 / 1M` hosted).
2. **Talyon Nexus-MoE Router:** Regime-aware meta-router combining specialist signals with causal spread gating and self-healing `LiveDriftGuard`.
3. **Talyon TradeLM INT8 (Local Reasoning LLM):** Compact Dory-2.0 looped attention + Engram N-gram memory financial & risk reasoning model (`~2.0 MB` GGUF v3, `>270–720 tok/s` on 1 CPU core, bit-exact Rust ↔ PyTorch INT8 parity).
4. **Non-Decision Specialists:** `MacroRegime (FRED)`, `TiltGuard`, `TailRisk`, `ExecCost`, and `NewsPulse v2`.

## Risk & AI Honesty Disclaimer
> Trading carries substantial risk of loss; you can lose all funds in your account. Simulated, backtested, and out-of-sample past results **never guarantee future profit**. Any AI model can make mistakes, hallucinate, or fail during regime shifts. Use strictly at your own risk — always inspect the code, weights, and zero-leakage benchmarks and verify every result yourself.
"""

DATASET_CARD = """---
license: mit
task_categories:
  - text-generation
  - text-classification
tags:
  - finance
  - trading
  - risk-management
  - zero-leakage
---

# Talyon TradeLM Open Zero-Leakage Training Dataset

Open synthetic & structured financial reasoning traces used to train **Talyon TradeLM** from scratch with **strict anti-memorization hygiene**:
- Every numeric ratio (revenue growth, OCF, SBC, debt/EBITDA, VPIN, spread/ATR, OI delta, funding percentile, account equity, broker min-lot) is **randomly sampled** across realistic ranges.
- Uses strictly training-only symbols — **zero overlap** with any blind evaluation tickers (`VRTX-9`, `KLYX`, `ZNRQ`, `FUT-K9`, etc.) or blind benchmark numbers.
- Covers micro-account lot-step safety, correlated portfolio heat caps, L2 VPIN toxicity, live drift locks, true Owner FCF (`OCF - SBC`), futures term-structure × OI 4-quadrant dynamics, and causal market-structure × Time-of-Day RVOL setups.

> **Disclaimer:** Provided strictly for open AI research and education. Not financial advice.
"""


def main() -> None:
    try:
        from huggingface_hub import HfApi
    except ImportError:
        print("ERROR: `huggingface_hub` is not installed. Run inside an env with `huggingface_hub`.", file=sys.stderr)
        sys.exit(1)

    api = HfApi()
    who = api.whoami()
    print(f"Authenticated on Hugging Face as: {who.get('name')} (orgs: {[o.get('name') for o in who.get('orgs', [])]})", flush=True)

    # 1. Push Open Models Repo (`talyon/Talyon-Open-Trading-Models`)
    model_repo = "talyon/Talyon-Open-Trading-Models"
    api.create_repo(repo_id=model_repo, repo_type="model", exist_ok=True, private=False)
    if OPEN_FMT_DIR.exists():
        (OPEN_FMT_DIR / "README.md").write_text(MODEL_CARD, encoding="utf-8")
        api.upload_folder(
            folder_path=str(OPEN_FMT_DIR),
            repo_id=model_repo,
            repo_type="model",
            commit_message=f"Publish Talyon open trading weights (Safetensors, GGUF v3, ONNX) — {time.strftime('%Y-%m-%d')}",
        )
        print(f"Uploaded open model weights -> https://huggingface.co/{model_repo}", flush=True)

    # 2. Push Open Dataset Repo (`talyon/Talyon-TradeLM-Open-Dataset`)
    ds_repo = "talyon/Talyon-TradeLM-Open-Dataset"
    api.create_repo(repo_id=ds_repo, repo_type="dataset", exist_ok=True, private=False)
    if OPEN_DS_DIR.exists():
        (OPEN_DS_DIR / "README.md").write_text(DATASET_CARD, encoding="utf-8")
        api.upload_folder(
            folder_path=str(OPEN_DS_DIR),
            repo_id=ds_repo,
            repo_type="dataset",
            commit_message=f"Publish Talyon zero-leakage TradeLM training dataset — {time.strftime('%Y-%m-%d')}",
        )
        print(f"Uploaded open dataset -> https://huggingface.co/datasets/{ds_repo}", flush=True)


if __name__ == "__main__":
    main()
