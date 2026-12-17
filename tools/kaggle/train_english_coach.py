#!/usr/bin/env python3
"""Train Talyon's Small English Trading & Training Coach LLM on Kaggle / CUDA GPUs.

Produces a compact, plain-English conversational coach & trading-training model
(default base: `HuggingFaceTB/SmolLM2-360M-Instruct`, ~250 MB quantized Q4_K_M GGUF,
or `--base-model Qwen/Qwen2.5-1.5B-Instruct` for ~950 MB) that runs 100% locally
on Desktop, Server, or Mobile with zero cloud API costs.

Usage:
  # Verify dataset build locally (no GPU required):
  python3 tools/kaggle/train_english_coach.py --dry-run-dataset

  # Fine-tune LoRA & merge on Kaggle GPU (T4 / P100):
  python3 tools/kaggle/train_english_coach.py --output-dir /kaggle/working/talyon-coach
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
DEFAULT_DATASET_OUT = ROOT / "data" / "models" / "english_coach_dataset.jsonl"

SYSTEM_PROMPT = (
    "You are the Talyon Trading Coach, a calm, plain-English risk-first trading educator "
    "and assistant. You teach position sizing, risk discipline, market structure, charting, "
    "broker mechanics, and psychology clearly and concisely. You never give financial advice, "
    "never guarantee profits, and never place trades automatically."
)

# Core plain-English trading curriculum & general training Q&A pairs
ENGLISH_COACH_QA: list[tuple[str, str]] = [
    (
        "How do I calculate the right lot size for a trade?",
        "Decide your maximum cash risk first (typically 0.5% to 1% of account balance). "
        "Measure the distance from your entry to your stop loss in ticks or points, multiply "
        "by the instrument's tick value per 1.00 lot to get risk per lot, then divide your "
        "cash risk by risk per lot and round down. Never guess lot size before placing a stop.",
    ),
    (
        "Why is a daily loss limit non-negotiable?",
        "A hard daily loss limit stops one bad session or emotional tilt spiral from wiping "
        "out weeks of disciplined execution. Once the daily cap is reached, disarm execution, "
        "step away from the charts, and review your journal calmly the next day.",
    ),
    (
        "What is the difference between a Limit order and a Stop order?",
        "A Limit order fills at your chosen price or better — a Buy Limit sits below current "
        "price waiting for a pullback, and a Sell Limit sits above price. A Stop order triggers "
        "on momentum breakouts — a Buy Stop sits above current price and a Sell Stop sits below.",
    ),
    (
        "What does R-multiple (risk-to-reward) mean?",
        "1R is the exact amount you risk from entry to stop loss. If you risk £100 and make "
        "£200, that trade is +2R. Tracking results in R-multiples instead of raw currency lets "
        "you compare trade quality cleanly regardless of account size or instrument.",
    ),
    (
        "When should I move my stop loss to breakeven?",
        "Move to breakeven only after price clears a meaningful structural level or reaches "
        "at least 1R in your favour. Moving to breakeven too early chokes good entries during "
        "normal retests and turns winners into scratches.",
    ),
    (
        "How do correlated pairs increase my real risk?",
        "Taking 1% risk on EURUSD, 1% on GBPUSD, and 1% on XAUUSD longs at the same time is "
        "not three independent trades — they all short the US Dollar. Treat correlated positions "
        "as one combined risk bucket so a single USD spike cannot hit you three times.",
    ),
    (
        "What is a Fair Value Gap (FVG) and how should I respect it?",
        "A Fair Value Gap is a three-candle imbalance where the first candle's wick and the "
        "third candle's wick do not overlap, showing aggressive one-sided order flow. Avoid "
        "entering directly into a fresh opposing FVG right ahead of your target; wait for "
        "clearance or enter on a retest in the direction of higher-timeframe flow.",
    ),
    (
        "What is SMT divergence?",
        "Smart Money Technique (SMT) divergence occurs when two closely correlated markets "
        "(such as Gold and Silver, or US30 and NAS100) disagree at a swing high or low — one "
        "sweeps liquidity to a new extreme while its twin fails to confirm. Combined with "
        "session timing and structure, it warns of exhaustion.",
    ),
    (
        "How do I use Previous Day High (PDH), Previous Day Low (PDL), and Day Open (DO)?",
        "PDH and PDL mark the prior session's external liquidity pools where stops cluster, "
        "while Day Open separates premium (above DO) from discount (below DO). Watch how price "
        "behaves at PDH/PDL during London and New York opens rather than chasing mid-range.",
    ),
    (
        "Why do spreads widen around high-impact news like CPI or NFP?",
        "Liquidity providers pull resting orders seconds before major economic releases to "
        "avoid adverse selection. Spreads can jump 5x to 20x and cause heavy stop slippage, "
        "which is why pausing new entries 5 to 15 minutes before high-impact news protects edge.",
    ),
    (
        "What is the difference between linear, logarithmic, percent, indexed 100, and inverted chart scales?",
        "Linear shows equal price intervals. Logarithmic shows equal percentage moves, ideal "
        "for long-term trends. Percent and Indexed 100 normalize price from the visible start "
        "bar to 0% or 100 so you can compare relative performance cleanly. Inverted flips the "
        "axis upside-down to check directional bias objectively without narrative attachment.",
    ),
    (
        "How do multi-symbol formula charts help market analysis?",
        "Formula charts such as XAUUSD/EURUSD or (US30+NAS100)/2 let you view relative "
        "strength, inter-market ratios, and spreads as real OHLC candles. Watching Gold priced "
        "in Euros or Gold-to-Silver ratio often reveals macro shifts before the spot USD chart.",
    ),
    (
        "What is OHLC Magnet mode on a chart?",
        "Magnet mode snaps drawing anchors to the exact Open, High, Low, or Close of the bar "
        "under your cursor. Weak magnet snaps when your pointer is close to a wick or body, "
        "while Strong magnet always locks onto the nearest OHLC price for exact trendlines "
        "and Fibonacci levels.",
    ),
    (
        "How do I pass a prop-firm challenge without blowing drawdown rules?",
        "Cut risk per trade to 0.25%–0.5% so a normal 5-loss streak stays well inside a 4–5% "
        "daily drawdown cap. Respect equity-based trailing drawdown (unrealized PnL counts), "
        "avoid holding heavy size into high-impact news, and focus on consistent +1.5R to +2R "
        "setups instead of home runs.",
    ),
    (
        "Why do most traders fail after a big winning streak?",
        "Euphoria leads to oversizing, skipping checklist filters, and taking B-grade setups "
        "outside planned session hours. Keep risk fixed or step down slightly after an outlier "
        "week, and treat every trade as one sample out of the next hundred.",
    ),
    (
        "How should I review my trading journal each week?",
        "Tag every trade by setup, session, planned R:R, and whether you followed your rules. "
        "Separate outcome from execution: a rule-following loss is a good trade, while a lucky "
        "rule-breaking win is a dangerous habit. Cut the bottom 20% of setups and hours.",
    ),
    (
        "What does Bar Replay teach faster than live screen watching?",
        "Bar Replay compresses months of London and New York sessions into an hour of deliberate "
        "practice. By hiding the right side of the chart and stepping candle by candle across "
        "linked timeframes, you train pattern recognition, patience, and stop placement without "
        "risking real capital.",
    ),
    (
        "What is Volume Profile (VPVR) and Point of Control (POC)?",
        "Volume Profile displays traded volume horizontally across price levels rather than "
        "time. The Point of Control (POC) is the price with the highest traded volume (fair "
        "value), while High Volume Nodes act as magnets and Low Volume Nodes allow fast price "
        "travel.",
    ),
    (
        "How does slippage work on market and stop orders?",
        "A market order or triggered stop order executes against the best available liquidity "
        "in the order book. In fast markets or thin rollover hours (22:00 UTC), the fill price "
        "can differ from the quoted price. Keep stops wide enough that spread plus slippage "
        "stays a small fraction of 1R.",
    ),
    (
        "Why should I never average down into a losing trade?",
        "Adding to a losing position without a pre-planned scaled entry turns a controlled 1R "
        "loss into an exponential account-ending drawdown. If the invalidation level is broken, "
        "exit cleanly — you can always re-enter later if structure resets.",
    ),
    (
        "How do I verify an MT5 connection safely?",
        "Keep your MT5 trading password strictly on your own device or browser session — never "
        "share it with third-party servers. Confirm the exact broker server name (e.g. "
        "VantageMarkets-Live 3), check that quotes are ticking live, and verify symbol tick "
        "size and minimum lot size before arming execution.",
    ),
    (
        "What does Close All in Profit do?",
        "Close All in Profit closes only your currently profitable open positions while leaving "
        "other trades untouched, letting you bank green legs rapidly ahead of news or session "
        "close without manually clicking each ticket.",
    ),
]


def build_dataset(out_path: Path) -> int:
    """Combine core plain-English coach Q&A with `tools/train_trade_lm.py` dialogues."""
    pairs: list[tuple[str, str]] = list(ENGLISH_COACH_QA)

    # Pull existing grounded QA_DIALOGUES from tools/train_trade_lm.py if available
    try:
        sys.path.insert(0, str(ROOT / "tools"))
        import train_trade_lm  # type: ignore

        for q, a in getattr(train_trade_lm, "QA_DIALOGUES", []):
            q_clean = str(q).strip()
            a_clean = str(a).strip()
            if q_clean and a_clean:
                if not q_clean.endswith("?"):
                    q_clean = q_clean[0].upper() + q_clean[1:] + "?"
                a_fmt = a_clean[0].upper() + a_clean[1:]
                if not a_fmt.endswith("."):
                    a_fmt += "."
                pairs.append((q_clean, a_fmt))
    except Exception as exc:
        print(f"[warn] could not import tools/train_trade_lm.py dialogues: {exc}")

    # Deduplicate by lowercase question
    seen: set[str] = set()
    rows: list[dict] = []
    for q, a in pairs:
        key = q.lower().strip()
        if key in seen:
            continue
        seen.add(key)
        rows.append(
            {
                "messages": [
                    {"role": "system", "content": SYSTEM_PROMPT},
                    {"role": "user", "content": q},
                    {"role": "assistant", "content": a},
                ]
            }
        )

    out_path.parent.mkdir(parents=True, exist_ok=True)
    with out_path.open("w", encoding="utf-8") as fh:
        for row in rows:
            fh.write(json.dumps(row, ensure_ascii=False) + "\n")
    print(f"Wrote {len(rows)} plain-English training coach examples to {out_path}")
    return len(rows)


def train_lora(
    dataset_path: Path,
    base_model: str,
    output_dir: Path,
    epochs: int,
    lr: float,
    batch_size: int,
    max_seq_len: int,
) -> None:
    import torch
    from datasets import load_dataset
    from peft import LoraConfig, get_peft_model
    from transformers import (
        AutoModelForCausalLM,
        AutoTokenizer,
        DataCollatorForSeq2Seq,
        Trainer,
        TrainingArguments,
    )

    device = "cuda" if torch.cuda.is_available() else "cpu"
    dtype = torch.bfloat16 if (device == "cuda" and torch.cuda.is_bf16_supported()) else (
        torch.float16 if device == "cuda" else torch.float32
    )
    print(f"Loading base model {base_model} on {device} ({dtype})...")
    tokenizer = AutoTokenizer.from_pretrained(base_model)
    if tokenizer.pad_token is None:
        tokenizer.pad_token = tokenizer.eos_token

    model = AutoModelForCausalLM.from_pretrained(base_model, torch_dtype=dtype)
    lora_cfg = LoraConfig(
        r=16,
        lora_alpha=32,
        lora_dropout=0.05,
        bias="none",
        task_type="CAUSAL_LM",
        target_modules=["q_proj", "k_proj", "v_proj", "o_proj", "gate_proj", "up_proj", "down_proj"],
    )
    model = get_peft_model(model, lora_cfg)
    model.print_trainable_parameters()

    raw = load_dataset("json", data_files=str(dataset_path), split="train")

    def tokenize(example: dict) -> dict:
        text = tokenizer.apply_chat_template(
            example["messages"], tokenize=False, add_generation_prompt=False
        )
        toks = tokenizer(text, truncation=True, max_length=max_seq_len, padding=False)
        toks["labels"] = list(toks["input_ids"])
        return toks

    ds = raw.map(tokenize, remove_columns=raw.column_names)

    adapter_dir = output_dir / "lora_adapter"
    merged_dir = output_dir / "merged_hf"
    args = TrainingArguments(
        output_dir=str(adapter_dir),
        num_train_epochs=epochs,
        per_device_train_batch_size=batch_size,
        gradient_accumulation_steps=max(1, 8 // batch_size),
        learning_rate=lr,
        warmup_ratio=0.08,
        logging_steps=5,
        save_strategy="no",
        fp16=(dtype == torch.float16),
        bf16=(dtype == torch.bfloat16),
        report_to=[],
    )
    trainer = Trainer(
        model=model,
        args=args,
        train_dataset=ds,
        data_collator=DataCollatorForSeq2Seq(tokenizer, pad_to_multiple_of=8),
    )
    trainer.train()

    merged = model.merge_and_unload()
    merged_dir.mkdir(parents=True, exist_ok=True)
    merged.save_pretrained(merged_dir, safe_serialization=True)
    tokenizer.save_pretrained(merged_dir)
    print(f"Saved merged English Trading Coach model to {merged_dir}")


def main() -> None:
    ap = argparse.ArgumentParser(description="Train Talyon's small English Trading & Training Coach LLM")
    ap.add_argument("--dataset", type=Path, default=DEFAULT_DATASET_OUT)
    ap.add_argument("--base-model", default="HuggingFaceTB/SmolLM2-360M-Instruct")
    ap.add_argument("--output-dir", type=Path, default=ROOT / "data" / "models" / "english_coach")
    ap.add_argument("--epochs", type=int, default=6)
    ap.add_argument("--lr", type=float, default=2e-4)
    ap.add_argument("--batch-size", type=int, default=4)
    ap.add_argument("--max-seq-len", type=int, default=512)
    ap.add_argument("--dry-run-dataset", action="store_true", help="Only build & verify dataset JSONL")
    args = ap.parse_args()

    build_dataset(args.dataset)
    if args.dry_run_dataset:
        return
    train_lora(
        dataset_path=args.dataset,
        base_model=args.base_model,
        output_dir=args.output_dir,
        epochs=args.epochs,
        lr=args.lr,
        batch_size=args.batch_size,
        max_seq_len=args.max_seq_len,
    )


if __name__ == "__main__":
    main()
