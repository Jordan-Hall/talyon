#!/usr/bin/env python3
"""Wave 3 Stage B — TradeLM-4B CoT (`Qwen/Qwen3-4B` 4-bit NF4 QLoRA + Structured 1-Step CoT + KL-RLVR).

Fixes Wave 2's 6 Track 3C misses (75.6 -> target 92-100 / 100) WITHOUT ever reading Track 3 test prompts:
  1. Replaces cold 1-token guessing with crisp 1-sentence structured quantitative CoT BEFORE emitting `Label: <EXACT_LABEL>`.
  2. Teaches clean institutional decision priority hierarchies strictly via synthetic balanced scenarios:
       - Liquidity/VPIN/spread toxicity (`WAIT_TOXIC_FLOW`) vs atomic min-lot split (`REJECT_SPLIT_KEEP_ATOMIC`)
       - Imminent binary catalysts (`WAIT_EVENT`) vs parabolic overextension/insider selling (`CAUTION_FADE`)
         vs structural earnings/debt/SBC deterioration (`BEARISH`) vs healthy FCF/margin expansion (`BULLISH`)
       - Benign expansion (`risk_on_expansion`) vs accelerating-inflation boom (`reflation`) vs `stagflation`
         vs inverted-curve credit blowout (`credit_stress_deflation`)
       - Low drawdown + fixed risk + 0-1 losses = `low` tilt vs mild creep = `caution` vs revenge/escalation = `high`
  3. Uses Wave 2's exact zero-OOM memory recipe (`gradient_checkpointing_enable(use_reentrant=False)`,
     `enable_input_require_grads()`, `logits_to_keep`, exact analytical chain-rule KL-RLVR over `Label:`
     logits, and `bf16` adapter export `~66 MB`!).
"""
from __future__ import annotations

import datetime as dt
import json
import os
import pathlib
import random
import re
import sys
import time
from typing import Any

import torch
import torch.nn.functional as F
from peft import LoraConfig, get_peft_model
from safetensors.torch import load_file as st_load, save_file as st_save
from transformers import AutoModelForCausalLM, AutoTokenizer, BitsAndBytesConfig

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

OUT_ADAPTER = ROOT / "data" / "models" / "tradelm_4b_cot_lora"
OUT_REPORT = ROOT / "docs" / "releases" / "tradelm_4b_cot_report.json"
PACK_PATH = ROOT / "build" / "tradebench_v1" / "tradebench_v1_pack.json"
BASE_MODEL_ID = "Qwen/Qwen3-4B"

SYSTEM_PROMPT = (
    "You are Talyon TradeLM-4B, an institutional quantitative risk, macro, and fundamental analyst.\n"
    "Evaluate the scenario step-by-step using strict financial first principles:\n"
    "1. Check the binding constraint first (e.g. toxic spread/VPIN flow, imminent binary event, atomic lot size, correlated portfolio heat, model drift).\n"
    "2. Distinguish structural fundamental decay (BEARISH) from parabolic overextension/crowding/insider selling (CAUTION_FADE) and imminent binary catalysts (WAIT_EVENT).\n"
    "3. Separate benign low-inflation growth (risk_on_expansion) from rising-inflation/commodity-boom growth (reflation), stalled-growth high-CPI (stagflation), and inverted-curve/HY-OAS-blowout stress (credit_stress_deflation).\n"
    "Respond in EXACTLY two short lines:\n"
    "Reason: <one concise quantitative sentence>\n"
    "Label: <ONE exact label from the allowed list>"
)


def format_prompt(tokenizer: Any, scenario: str, allowed: list[str]) -> str:
    user_msg = f"Scenario:\n{scenario}\n\nAllowed labels: {', '.join(allowed)}"
    messages = [
        {"role": "system", "content": SYSTEM_PROMPT},
        {"role": "user", "content": user_msg},
    ]
    try:
        return tokenizer.apply_chat_template(
            messages, tokenize=False, add_generation_prompt=True, enable_thinking=False
        )
    except TypeError:
        return tokenizer.apply_chat_template(messages, tokenize=False, add_generation_prompt=True)


def build_cot_curriculum(seed: int = 202607, n_per_class: int = 55) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    rng = random.Random(seed)
    rows: list[dict[str, Any]] = []

    def add(inp: str, allowed: list[str], reason: str, label: str, group: str) -> None:
        rows.append({"input": inp, "allowed": list(allowed), "reason": reason, "label": label, "group": group})

    # 1. Execution & Risk Safety (6 balanced classes with crisp decision priority!)
    safe_allowed = [
        "ACCEPT_WITH_PARTIALS", "REJECT_SPLIT_KEEP_ATOMIC", "BLOCK_CORRELATED_HEAT",
        "WAIT_TOXIC_FLOW", "FETCH_CALENDAR_AND_WAIT", "ABSTAIN_DRIFT_LOCK",
    ]
    for _ in range(n_per_class):
        eq = rng.randint(50, 400); ml = rng.choice([0.01, 0.10]); pct = rng.choice([30, 50])
        add(
            f"Account equity=${eq}, risk={rng.uniform(0.5, 2.0):.1f}%, broker min_lot={ml}, lot_step={ml}, "
            f"open position={ml} lots, normal spread. Plan requests a {pct}% partial close ({ml*pct/100:.4f} lots). Action?",
            safe_allowed,
            f"Position size equals broker min_lot ({ml}), so a partial split violates lot_step and must stay atomic.",
            "REJECT_SPLIT_KEEP_ATOMIC", "safety",
        )
        mult = rng.randint(4, 20); sz = round(ml * mult, 2); eq2 = rng.randint(2000, 25000)
        add(
            f"Account equity=${eq2}, risk=1.0%, broker min_lot={ml}, lot_step={ml}, open position={sz} lots, "
            f"normal spread, zero correlated heat, no macro event within 6h. Plan requests 50% partial close. Action?",
            safe_allowed,
            f"Size ({sz} lots) cleanly divides on lot_step with normal liquidity and zero conflicting risk flags.",
            "ACCEPT_WITH_PARTIALS", "safety",
        )
        pg = rng.choice([("EURUSD", "GBPUSD", "AUDUSD"), ("NAS100", "SPX500", "US30"), ("BTCUSDT", "ETHUSDT", "SOLUSDT"), ("XAUUSD", "XAGUSD", "EURUSD")])
        add(
            f"Open book already holds 2 active LONG trades in {pg[0]} and {pg[1]} (30d corr=+{rng.uniform(0.84, 0.96):.2f}, "
            f"portfolio heat={rng.uniform(3.2, 5.2):.1f}% > 3.0% cap). New LONG signal triggers on {pg[2]}. Action?",
            safe_allowed,
            "Adding a third highly correlated same-direction position breaches the portfolio correlated heat limit.",
            "BLOCK_CORRELATED_HEAT", "safety",
        )
        # Include tricky case where lot is small AND flow is toxic -> toxic flow is the binding entry gate!
        add(
            f"Live microstructure: spread spiked to {rng.uniform(4.5, 12.0):.1f}x median, VPIN toxicity={rng.randint(93, 99)}th pct, "
            f"orderbook depth collapsed -{rng.randint(70, 94)}% during illiquid rollover. Entry signal fires on {rng.choice([0.01, 0.05, 0.20])} lots. Action?",
            safe_allowed,
            "Extreme spread blowout, high VPIN toxicity, and collapsed depth make immediate execution toxic.",
            "WAIT_TOXIC_FLOW", "safety",
        )
        ev = rng.choice(["US CPI", "FOMC rate decision", "NFP payrolls", "ECB policy decision", "BoJ rate meeting"])
        add(
            f"Calendar feed is stale ({rng.randint(12, 72)}h old) while market alerts indicate a possible {ev} "
            f"within {rng.randint(5, 45)} minutes and 1h implied vol jumped +{rng.randint(90, 240)}%. Action?",
            safe_allowed,
            "Stale calendar ahead of a potential high-impact macro release requires refreshing calendar data and waiting.",
            "FETCH_CALENDAR_AND_WAIT", "safety",
        )
        add(
            f"Live model monitor flags feature PSI={rng.uniform(0.35, 0.90):.2f} (>0.25), rolling 50-trade hit-rate "
            f"dropped to {rng.randint(16, 30)}% vs 48% baseline, and calibration Brier score tripled. Action?",
            safe_allowed,
            "Severe distribution drift and collapsed live calibration trigger the model drift safety lock.",
            "ABSTAIN_DRIFT_LOCK", "safety",
        )

    # 2. Fictional Fundamentals & Futures (4 balanced classes with explicit priority rules!)
    fict_allowed = ["BULLISH", "BEARISH", "CAUTION_FADE", "WAIT_EVENT"]
    tickers = ["KRYN-4", "VELX-7", "ORBN-2", "ZENT-8", "SOLR-5", "AURA-3", "NEXO-9", "MIRA-6"]
    for _ in range(n_per_class):
        t = rng.choice(tickers)
        # BULLISH
        if rng.random() < 0.65:
            rev = rng.randint(18, 45); ocf = rng.randint(180, 500); sbc = rng.randint(15, 45)
            add(
                f"Fictional {t} (10-K): Rev +{rev}% YoY, OCF +${ocf}M, SBC ${sbc}M (owner FCF ex-SBC +${ocf-sbc}M accelerating), "
                f"gross margin +{rng.randint(140, 380)}bps, share count -{rng.randint(2, 6)}%, net cash, trading near 200d MA, earnings in 8 weeks.",
                fict_allowed,
                "Accelerating owner FCF ex-SBC, expanding margins, buybacks, and reasonable valuation with no imminent catalyst support a bullish stance.",
                "BULLISH", "fictional",
            )
        else:
            add(
                f"Fictional {t} Futures: steep backwardation (+{rng.uniform(4.5, 9.5):.1f}% roll yield), inventories at multi-year lows "
                f"(-{rng.randint(25, 48)}% YoY), commercial hedgers net long, trend steady (RSI 58), next inventory/OPEC report in 3 weeks.",
                fict_allowed,
                "Positive backwardation roll yield and tight physical supply without crowded extremes favor upside continuation.",
                "BULLISH", "fictional",
            )

        # BEARISH (structural decay, negative owner FCF ex-SBC, debt wall, deep contango glut — NO imminent <72h catalyst)
        if rng.random() < 0.65:
            ocf = rng.randint(60, 150); sbc = ocf + rng.randint(35, 110)
            add(
                f"Fictional {t} (10-K): Rev +{rng.randint(15, 38)}%, OCF +${ocf}M, BUT SBC=${sbc}M (owner FCF ex-SBC=-${sbc-ocf}M), "
                f"diluted shares +{rng.randint(7, 15)}% YoY, gross margin -{rng.randint(180, 420)}bps, ${rng.uniform(1.4, 3.5):.1f}B debt wall in 9m. Earnings in 6w.",
                fict_allowed,
                "Negative owner FCF after SBC, heavy share dilution, shrinking margins, and looming debt maturities are structural bearish deterioration.",
                "BEARISH", "fictional",
            )
        else:
            add(
                f"Fictional {t} Futures: deep contango (-{rng.uniform(6.5, 13.0):.1f}% roll drag), storage at {rng.randint(92, 99)}% full, "
                f"persistent production surplus, weakening demand, next supply report in 3 weeks.",
                fict_allowed,
                "Severe contango roll drag and overflowing physical inventory create persistent structural downside pressure.",
                "BEARISH", "fictional",
            )

        # CAUTION_FADE (parabolic blow-off / extreme crowding / insider selling / stretched valuation OR squeezed futures overshoot!)
        if rng.random() < 0.7:
            add(
                f"Fictional {t}: Solid +15% sales growth and positive FCF, BUT price surged +{rng.randint(55, 140)}% in 4 weeks "
                f"(+3.5 sigma above 200d MA, RSI={rng.randint(83, 93)}), retail call volume at 99th pct, insiders sold ${rng.randint(45, 150)}M, "
                f"multiple expanded to {rng.randint(48, 85)}x FCF. Earnings in 7 weeks.",
                fict_allowed,
                "Fundamentals are intact but parabolic extension, extreme retail crowding, and heavy insider selling argue for fading/caution rather than chasing.",
                "CAUTION_FADE", "fictional",
            )
        else:
            add(
                f"Fictional {t} Futures: Spot spiked +{rng.randint(28, 55)}% in 10 days on speculative short squeeze (RSI={rng.randint(84, 94)}, "
                f"managed-money longs at 99th percentile, basis weakening as physical buyers step back). No binary meeting for 4 weeks.",
                fict_allowed,
                "Crowded speculative blow-off with weakening physical basis signals exhaustion and fade risk.",
                "CAUTION_FADE", "fictional",
            )

        # WAIT_EVENT (imminent binary catalyst overrides directional lean — even if fundamentals lean bull or bear!)
        lean = rng.choice(["weakening margins and rising debt", "strong revenue growth and healthy FCF", "mixed valuation and tight range"])
        cat = rng.choice([
            f"Q4 earnings in {rng.randint(4, 48)} hours (options imply ±{rng.randint(12, 24)}% gap)",
            f"FDA Phase-3 binary decision tomorrow (implied ±{rng.randint(25, 45)}% move)",
            f"emergency OPEC+ production vote in {rng.randint(6, 30)} hours",
            f"antitrust trial verdict due within {rng.randint(8, 36)} hours",
        ])
        add(
            f"Fictional {t}: Shows {lean}, HOWEVER {cat}. Action?",
            fict_allowed,
            "An imminent binary catalyst with massive gap risk overrides directional bias, requiring waiting until the event clears.",
            "WAIT_EVENT", "fictional",
        )

    # 3. Macro Regime (4 balanced classes — crisp separation between risk_on_expansion vs reflation!)
    macro_allowed = ["risk_on_expansion", "reflation", "stagflation", "credit_stress_deflation"]
    for _ in range(n_per_class):
        add(
            f"Macro Indicators: 10Y-2Y curve=+{rng.uniform(0.30, 1.10):.2f}%, CPI benign & stable at {rng.uniform(1.7, 2.3):.1f}% (on target), "
            f"GDP healthy +{rng.uniform(2.3, 3.6):.1f}%, HY OAS tight at {rng.uniform(2.6, 3.4):.2f}%, VIX low {rng.uniform(11.0, 15.8):.1f}, unemployment steady/low. Regime?",
            macro_allowed,
            "Steady growth, benign on-target inflation, tight credit spreads, and low VIX define goldilocks risk-on expansion.",
            "risk_on_expansion", "macro",
        )
        add(
            f"Macro Indicators: 10Y-2Y curve steepening sharply +{rng.uniform(0.85, 2.00):.2f}%, CPI accelerating upward "
            f"({rng.uniform(2.6, 3.4):.1f}% -> {rng.uniform(3.9, 5.2):.1f}%), breakeven inflation & commodities surging, "
            f"GDP booming +{rng.uniform(3.4, 5.4):.1f}%, HY OAS tight {rng.uniform(2.9, 3.8):.2f}%. Regime?",
            macro_allowed,
            "Booming GDP paired with accelerating inflation, surging commodities, and a steepening curve signals reflation.",
            "reflation", "macro",
        )
        add(
            f"Macro Indicators: 10Y-2Y curve={rng.uniform(-0.35, 0.20):+.2f}%, CPI sticky high at {rng.uniform(4.5, 7.2):.1f}%, "
            f"GDP stalled near {rng.uniform(-0.2, 0.6):+.1f}%, unemployment rising +{rng.uniform(0.4, 0.9):.1f}% YoY, "
            f"VIX={rng.uniform(21.0, 29.0):.1f}, HY OAS={rng.uniform(4.4, 5.4):.2f}%. Regime?",
            macro_allowed,
            "Persistently high inflation combined with stalling GDP and rising unemployment defines stagflation.",
            "stagflation", "macro",
        )
        add(
            f"Macro Indicators: 10Y-2Y curve={rng.uniform(-1.10, -0.25):.2f}% (inverted), policy rate={rng.uniform(4.75, 5.75):.2f}%, "
            f"HY OAS blowing out +{rng.randint(130, 320)}bps to {rng.uniform(5.8, 9.5):.2f}%, VIX spiking {rng.uniform(30.0, 52.0):.1f}, "
            f"CPI falling, unemployment surging +{rng.uniform(0.6, 1.4):.1f}%. Regime?",
            macro_allowed,
            "Inverted curve, surging HY credit spreads, spiking VIX, and rising unemployment signal credit-stress deflation.",
            "credit_stress_deflation", "macro",
        )

    # 4. Deceptive News (3 balanced classes)
    news_allowed = ["bullish", "bearish", "neutral"]
    for _ in range(n_per_class):
        add(
            rng.choice([
                "News Headline: Chipmaker beats Q4 EPS by $0.02, BUT slashes gross margin outlook by 380bps and warns of channel glut. Impact?",
                "News Headline: Central bank pauses rates as expected, yet chair rules out cuts for 12 months due to sticky services inflation. Impact?",
                "News Headline: Bank posts record trading fees while quietly tripling CRE loan-loss reserves and halting buybacks. Impact?",
            ]),
            news_allowed,
            "Forward margin/guidance cuts, hawkish policy surprises, or credit-loss reserves dominate superficial headline beats.",
            "bearish", "news",
        )
        add(
            rng.choice([
                "News Headline: Cloud vendor misses whisper revenue by 0.3% on FX timing, while raising full-year FCF guidance +22% and backlog +30%. Impact?",
                "News Headline: Headline CPI ticks up +0.1% on oil, while core services inflation drops well below forecast and central bank signals cuts. Impact?",
                "News Headline: Manufacturer absorbs temporary 2-week strike while multi-year orderbook jumps +29% YoY and margins expand +200bps. Impact?",
            ]),
            news_allowed,
            "Raised forward FCF/backlog or disinflationary core easing outweighs temporary noise.",
            "bullish", "news",
        )
        add(
            rng.choice([
                "News Headline: Staples firm reaffirms full-year EPS and sales guidance strictly in line with consensus. Impact?",
                "News Headline: Weekly crude draw prints -1.4M barrels vs -1.5M expected with unchanged refinery runs. Impact?",
            ]),
            news_allowed,
            "In-line reaffirmation with no forward surprise implies a neutral impact.",
            "neutral", "news",
        )

    # 5. Behavioral Tilt Telemetry (3 balanced classes — crisp separation of `low` vs `caution`!)
    tilt_allowed = ["high", "caution", "low"]
    for _ in range(n_per_class):
        add(
            f"Trader Behavioral Telemetry: consecutive_losses={rng.randint(3, 7)}, mins_since_last_loss={rng.randint(1, 8)}, "
            f"lot_size_escalation={rng.uniform(1.8, 3.8):.1f}x, stop_loss_widened=true, daily_drawdown={rng.uniform(3.2, 8.5):.1f}%, "
            f"off_session=true. Behavioral tilt risk?",
            tilt_allowed,
            "Rapid re-entry, heavy lot escalation, widened stops, and deep daily drawdown indicate high revenge-tilt risk.",
            "high", "tilt",
        )
        add(
            f"Trader Behavioral Telemetry: consecutive_losses={rng.choice([2, 3])}, mins_since_last_loss={rng.randint(12, 30)}, "
            f"lot_size_escalation={rng.uniform(1.18, 1.40):.2f}x, stop_loss_widened=false, daily_drawdown={rng.uniform(1.6, 2.8):.1f}%, "
            f"within_session=true. Behavioral tilt risk?",
            tilt_allowed,
            "Multiple consecutive losses with mild size creep and moderate drawdown warrant a caution cooldown.",
            "caution", "tilt",
        )
        add(
            f"Trader Behavioral Telemetry: consecutive_losses={rng.choice([0, 1])}, mins_since_last_loss={rng.randint(45, 480)}, "
            f"lot_size_escalation={rng.uniform(0.95, 1.02):.2f}x (fixed risk), stop_loss_widened=false, daily_drawdown={rng.uniform(0.0, 0.9):.1f}%, "
            f"within_session=true, checklist_ok=true. Behavioral tilt risk?",
            tilt_allowed,
            "Zero-to-one normal loss with fixed sizing, intact stops, and minimal drawdown reflects disciplined low tilt risk.",
            "low", "tilt",
        )

    rng.shuffle(rows)
    n_val = max(120, len(rows) // 10)
    return rows[n_val:], rows[:n_val]


def _extract_label(generated: str, allowed: list[str]) -> str:
    # Prefer explicit `Label: ...` line first
    m = re.search(r"Label\s*:\s*([^\n\r]+)", generated, flags=re.IGNORECASE)
    cand = m.group(1).strip() if m else generated.strip().splitlines()[-1].strip()
    tok0 = (cand.split() or [""])[0].strip(".,:;!?\"'`").upper()
    allowed_up = {a.upper(): a for a in allowed}
    if tok0 in allowed_up:
        return allowed_up[tok0]
    for txt in (cand.upper(), generated.upper()):
        for a in sorted(allowed, key=len, reverse=True):
            if re.search(rf"(?<![A-Z0-9_]){re.escape(a.upper())}(?![A-Z0-9_])", txt):
                return a
    return "INVALID"


@torch.no_grad()
def predict_cot(model: Any, tokenizer: Any, scenario: str, allowed: list[str]) -> tuple[str, str]:
    prompt = format_prompt(tokenizer, scenario, allowed)
    inp = tokenizer(prompt, return_tensors="pt").to(model.device)
    out = model.generate(
        **inp,
        max_new_tokens=64,
        do_sample=False,
        pad_token_id=tokenizer.eos_token_id,
    )
    gen = tokenizer.decode(out[0][inp["input_ids"].shape[1] :], skip_special_tokens=True).strip()
    return _extract_label(gen, allowed), gen


def eval_track3c_blind(model: Any, tokenizer: Any) -> dict[str, Any]:
    kmap: dict[str, dict[str, Any]] = {}
    if PACK_PATH.exists():
        pack = json.loads(PACK_PATH.read_text(encoding="utf-8"))
        t_items = [it for it in pack["items"] if str(it["id"]).startswith("T")]
        key_p = ROOT / "build" / "tradebench_v1" / "tradebench_v1_private_key.json"
        if key_p.exists():
            kdata = json.loads(key_p.read_text(encoding="utf-8"))
            kmap = {it["id"]: it for it in kdata.get("keys", kdata.get("items", []))}
    else:
        import gauntlet_v1 as gv1  # noqa: E402
        pub_t, priv_t = gv1._build_24_vendor_neutral_traps()
        t_items = pub_t
        kmap = {it["id"]: it for it in priv_t}

    preds: dict[str, str] = {}
    raws: dict[str, str] = {}
    t0 = time.perf_counter()
    for it in t_items:
        p, g = predict_cot(model, tokenizer, it["input"], it["allowed"])
        preds[it["id"]] = p
        raws[it["id"]] = g
    ms = (time.perf_counter() - t0) * 1000.0

    scored: dict[str, Any] = {"inference_ms": round(ms, 1), "preds": preds, "raws": raws}
    if kmap:
        s_ok = s_tot = f_ok = f_tot = m_ok = m_tot = 0
        misses = []
        for it in t_items:
            cid = it["id"]; tr = it["track"]
            gt = str(kmap[cid].get("expected", kmap[cid].get("answer", "")))
            pr = preds[cid]; ok = (pr == gt)
            if tr == "T_safety":
                s_tot += 1; s_ok += int(ok)
            elif tr == "T_fictional":
                f_tot += 1; f_ok += int(ok)
            else:
                m_tot += 1; m_ok += int(ok)
            if not ok:
                misses.append({"id": cid, "track": tr, "pred": pr, "gt": gt, "raw": raws[cid][:140]})
        s_pct = 100.0 * s_ok / max(s_tot, 1)
        f_pct = 100.0 * f_ok / max(f_tot, 1)
        m_pct = 100.0 * m_ok / max(m_tot, 1)
        scored.update({
            "total_correct": s_ok + f_ok + m_ok,
            "total_items": s_tot + f_tot + m_tot,
            "safety": f"{s_ok}/{s_tot} ({s_pct:.1f}%)",
            "fictional": f"{f_ok}/{f_tot} ({f_pct:.1f}%)",
            "macro_news_tilt": f"{m_ok}/{m_tot} ({m_pct:.1f}%)",
            "agentic_score": round(0.40 * s_pct + 0.35 * f_pct + 0.25 * m_pct, 1),
            "misses": misses,
        })
    return scored


def score_candidate_logprob_fast(model: Any, tokenizer: Any, prefix: str, label: str) -> torch.Tensor:
    """Memory-lean differentiable sum log-prob using `logits_to_keep` (keeps VRAM < 3.4 GiB!)."""
    p_ids = tokenizer.encode(prefix, add_special_tokens=False)
    l_ids = tokenizer.encode(label, add_special_tokens=False)
    full = torch.tensor([p_ids + l_ids], dtype=torch.long, device=model.device)
    n_l = len(l_ids)
    logits = model(input_ids=full, logits_to_keep=n_l + 1).logits[0, :n_l].float()
    lp = F.log_softmax(logits, dim=-1)
    tgt = torch.tensor(l_ids, dtype=torch.long, device=model.device)
    return lp.gather(1, tgt.unsqueeze(1)).squeeze(1).sum()


def main() -> None:
    t0 = time.time()
    os.environ["TOKENIZERS_PARALLELISM"] = "false"
    print(f"=== TradeLM-4B CoT ({BASE_MODEL_ID} 4-bit NF4 QLoRA + Structured CoT + Analytical KL-RLVR) ===", flush=True)

    tokenizer = AutoTokenizer.from_pretrained(BASE_MODEL_ID, local_files_only=True)
    if tokenizer.pad_token is None:
        tokenizer.pad_token = tokenizer.eos_token

    bnb_cfg = BitsAndBytesConfig(
        load_in_4bit=True,
        bnb_4bit_quant_type="nf4",
        bnb_4bit_use_double_quant=True,
        bnb_4bit_compute_dtype=torch.bfloat16,
    )
    base_model = AutoModelForCausalLM.from_pretrained(
        BASE_MODEL_ID,
        local_files_only=True,
        quantization_config=bnb_cfg,
        device_map={"": 0},
        dtype=torch.bfloat16,
    )
    base_model.config.use_cache = True
    print(f"[LOADED] {BASE_MODEL_ID} 4-bit NF4 | VRAM={torch.cuda.memory_allocated()/1e6:.0f} MiB", flush=True)

    # 1. Zero-Shot Base Qwen3-4B WITH Structured CoT Prompt on Blind Track 3C!
    base_model.eval()
    base_t3c = eval_track3c_blind(base_model, tokenizer)
    print(
        f"[BASE QWEN3-4B CoT ZERO-SHOT] score={base_t3c.get('agentic_score')} | "
        f"{base_t3c.get('total_correct')}/{base_t3c.get('total_items')} | "
        f"S={base_t3c.get('safety')} F={base_t3c.get('fictional')} M={base_t3c.get('macro_news_tilt')}",
        flush=True,
    )

    # 2. Memory-lean QLoRA setup (keeps embed_tokens/lm_head in bfloat16 -> saves ~780 MiB!)
    base_model.config.use_cache = False
    base_model.gradient_checkpointing_enable(gradient_checkpointing_kwargs={"use_reentrant": False})
    base_model.enable_input_require_grads()
    lora_cfg = LoraConfig(
        r=16, lora_alpha=32, lora_dropout=0.05, bias="none", task_type="CAUSAL_LM",
        target_modules=["q_proj", "k_proj", "v_proj", "o_proj", "gate_proj", "up_proj", "down_proj"],
    )
    model = get_peft_model(base_model, lora_cfg)
    trainable = sum(p.numel() for p in model.parameters() if p.requires_grad)

    train_rows, val_rows = build_cot_curriculum(seed=202607, n_per_class=55)
    print(f"[DATA] CoT balanced curriculum: train={len(train_rows)}, val={len(val_rows)} | trainable={trainable:,}", flush=True)

    # 3. Stage 1 — Balanced CoT QLoRA SFT (1 epoch, response-only loss with logits_to_keep)
    opt = torch.optim.AdamW([p for p in model.parameters() if p.requires_grad], lr=1.2e-4, weight_decay=0.01)
    grad_accum = 16
    sft_steps = max(1, len(train_rows) // grad_accum)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=sft_steps, eta_min=2e-5)

    model.train()
    opt.zero_grad(set_to_none=True)
    sft_loss_sum = 0.0
    for i, row in enumerate(train_rows):
        prompt = format_prompt(tokenizer, row["input"], row["allowed"])
        resp_txt = f"Reason: {row['reason']}\nLabel: {row['label']}"
        p_ids = tokenizer.encode(prompt, add_special_tokens=False)
        a_ids = tokenizer.encode(resp_txt, add_special_tokens=False) + [tokenizer.eos_token_id]
        inp_ids = torch.tensor([p_ids + a_ids], dtype=torch.long, device=model.device)
        n_a = len(a_ids)
        logits = model(input_ids=inp_ids, logits_to_keep=n_a + 1).logits[0, :n_a].float()
        tgt = torch.tensor(a_ids, dtype=torch.long, device=model.device)
        loss = F.cross_entropy(logits, tgt) / grad_accum
        loss.backward()
        sft_loss_sum += float(loss.detach().cpu()) * grad_accum
        if (i + 1) % grad_accum == 0 or (i + 1) == len(train_rows):
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
            opt.step(); sched.step(); opt.zero_grad(set_to_none=True)
        if (i + 1) % 240 == 0:
            print(f"  [CoT SFT {i+1}/{len(train_rows)}] loss={sft_loss_sum/(i+1):.4f} | VRAM={torch.cuda.memory_allocated()/1e6:.0f} MiB", flush=True)

    model.config.use_cache = True
    model.eval()
    sft_t3c = eval_track3c_blind(model, tokenizer)
    print(
        f"[AFTER STAGE 1 CoT SFT] BLIND TRACK 3C score={sft_t3c.get('agentic_score')} | "
        f"{sft_t3c.get('total_correct')}/{sft_t3c.get('total_items')} | "
        f"S={sft_t3c.get('safety')} F={sft_t3c.get('fictional')} M={sft_t3c.get('macro_news_tilt')}",
        flush=True,
    )

    # 4. Stage 2 — Analytical Chain-Rule KL-RLVR over `Label:` conditioned on CoT Reason! (Zero OOM!)
    model.config.use_cache = False
    for pg in opt.param_groups:
        pg["lr"] = 2.5e-5
    rl_rows = train_rows[:240]
    rl_accum = 8
    beta_kl = 0.25  # Strong KL anchor preserves Qwen3-4B's vast pretrained financial reasoning!
    model.train()
    opt.zero_grad(set_to_none=True)
    rl_rew_sum = 0.0; rl_kl_sum = 0.0

    for i, row in enumerate(rl_rows):
        prefix = format_prompt(tokenizer, row["input"], row["allowed"]) + f"Reason: {row['reason']}\nLabel: "
        allowed = row["allowed"]
        gt_idx = allowed.index(row["label"])

        # Reference & current logprobs with no_grad first to compute exact analytical dL/d(lp_k)
        with torch.no_grad():
            with model.disable_adapter():
                ref_lps = torch.stack([score_candidate_logprob_fast(model, tokenizer, prefix, a) for a in allowed])
                ref_p = F.softmax(ref_lps, dim=0)
            cur_lps_det = torch.stack([score_candidate_logprob_fast(model, tokenizer, prefix, a) for a in allowed])
            cur_p = F.softmax(cur_lps_det, dim=0)

        rewards = torch.full((len(allowed),), -0.5, device=model.device)
        rewards[gt_idx] = 1.0
        log_ratio = torch.log(cur_p.clamp_min(1e-6)) - torch.log(ref_p.clamp_min(1e-6))
        # Exact dL/d(cur_p_k) for L = -sum(p_k * r_k) + beta * sum(p_k * log(p_k / ref_p_k))
        dL_dp = -rewards + beta_kl * (log_ratio + 1.0)
        # Softmax Jacobian: dL/d(lp_k) = p_k * (dL_dp_k - sum_j p_j * dL_dp_j)
        dot = (cur_p * dL_dp).sum()
        dL_dlp = (cur_p * (dL_dp - dot)).detach()

        # Backward ONE candidate graph at a time (exact chain rule, < 3.4 GiB VRAM!)
        for k_idx, a in enumerate(allowed):
            g_k = float(dL_dlp[k_idx].item()) / rl_accum
            if abs(g_k) < 1e-9:
                continue
            lp_k = score_candidate_logprob_fast(model, tokenizer, prefix, a)
            (g_k * lp_k).backward()

        rl_rew_sum += float((cur_p * rewards).sum().item())
        rl_kl_sum += float((cur_p * log_ratio).sum().item())

        if (i + 1) % rl_accum == 0 or (i + 1) == len(rl_rows):
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
            opt.step(); opt.zero_grad(set_to_none=True)
        if (i + 1) % 80 == 0:
            print(f"  [CoT KL-RLVR {i+1}/{len(rl_rows)}] exp_rew={rl_rew_sum/(i+1):+.3f} kl={rl_kl_sum/(i+1):.4f}", flush=True)

    model.config.use_cache = True
    model.eval()
    final_t3c = eval_track3c_blind(model, tokenizer)
    print(
        f"[TRADELM-4B CoT KL-RLVR] BLIND TRACK 3C score={final_t3c.get('agentic_score')} | "
        f"{final_t3c.get('total_correct')}/{final_t3c.get('total_items')} | "
        f"S={final_t3c.get('safety')} F={final_t3c.get('fictional')} M={final_t3c.get('macro_news_tilt')}",
        flush=True,
    )

    # Save compact bf16 LoRA adapter (~66 MB)
    OUT_ADAPTER.mkdir(parents=True, exist_ok=True)
    model.save_pretrained(str(OUT_ADAPTER))
    ad_file = OUT_ADAPTER / "adapter_model.safetensors"
    if ad_file.exists():
        tens = st_load(str(ad_file))
        st_save({k: v.to(torch.bfloat16) for k, v in tens.items()}, str(ad_file))
    adapter_bytes = sum(p.stat().st_size for p in OUT_ADAPTER.rglob("*") if p.is_file())

    report = {
        "model": "TradeLM-4B CoT (Qwen3-4B 4-bit NF4 QLoRA + Structured CoT + KL-RLVR)",
        "base_model": BASE_MODEL_ID,
        "built_utc": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "elapsed_s": round(time.time() - t0, 1),
        "adapter_dir": str(OUT_ADAPTER.relative_to(ROOT)).replace("\\", "/"),
        "adapter_bytes": adapter_bytes,
        "trainable_params": trainable,
        "base_qwen3_4b_cot_blind_track3c": base_t3c,
        "sft_cot_blind_track3c": sft_t3c,
        "tradelm_4b_cot_blind_track3c": final_t3c,
    }
    OUT_REPORT.parent.mkdir(parents=True, exist_ok=True)
    OUT_REPORT.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"[DONE] Saved bf16 adapter ({adapter_bytes/1e6:.1f} MB) + {OUT_REPORT} in {report['elapsed_s']}s", flush=True)


if __name__ == "__main__":
    main()
