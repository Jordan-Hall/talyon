# Talyon Kaggle GPU Training Suite

Use Kaggle's free **GPU T4 x2 / P100** quota (30 hrs/week) to train and export all three Talyon on-device AI models with zero local GPU cost:

1. **Decision Models v3 (`swing.json`, `scalp.json`)** — 24-feature strictly causal Triple-Barrier MLP (`tools/train_gpu.py`) loaded natively by `crates/talyon-core/src/trade_model.rs` on Android, iOS, Desktop, and Web/Hub.
2. **In-Rust `TradeLM` (`trade_lm.json`)** — compact (<4 MB, <2 ms CPU) causal transformer (`tools/train_trade_lm.py`) for review-controller routing & plain-English trading Q&A.
3. **Small English Trading & Training Coach LLM (`talyon-coach-q4_k_m.gguf`)** — fine-tuned on `HuggingFaceTB/SmolLM2-360M-Instruct` (~250 MB Q4_K_M) or `Qwen/Qwen2.5-1.5B-Instruct` (~950 MB Q4_K_M) via `tools/kaggle/train_english_coach.py` for general offline plain-English trading education & coaching.

## Quick Start (3 Steps)

1. Upload [`talyon_kaggle_train.ipynb`](talyon_kaggle_train.ipynb) to [kaggle.com/code](https://www.kaggle.com/code).
2. In the right sidebar, set **Accelerator → GPU T4 x2** (or P100) and **Internet → On**, then click **Run All**.
3. Download `/kaggle/working/talyon-models.tar.gz` and extract into your `talyon-hub` models directory (`data/models/`), which serves every device automatically via `GET /v1/models/<file>`.

## Local Dataset Verification (No GPU)

```bash
python3 tools/kaggle/train_english_coach.py --dry-run-dataset
```
