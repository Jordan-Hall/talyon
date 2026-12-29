#!/usr/bin/env python3
"""Render a keynote-grade 1600x900 16:9 dark-theme comparison card (pure Pillow, crisp typography)
for replying to @t1anyufan (`github.com/HKUDS/AI-Trader` Dec 2026 refactor) with exact Talyon-TradeBench v1.1 numbers!"""
from __future__ import annotations

import json
import pathlib
import sys

from PIL import Image, ImageDraw, ImageFont

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import score_live66_v1 as sl2  # noqa: E402
import score_v1 as sv1  # noqa: E402

HKUDS_JSON = ROOT / "build" / "tradebench_v1" / "hkuds_ai_trader_benchmark.json"
OUT_PNG = ROOT / "build" / "tradebench_v1" / "hkuds_ai_trader_benchmark_card.png"
OUT_SUMMARY = ROOT / "build" / "tradebench_v1" / "hkuds_ai_trader_summary.json"


def _font(size: int, bold: bool = False, mono: bool = False) -> ImageFont.FreeTypeFont:
    cands = (
        ["C:/Windows/Fonts/consolab.ttf", "C:/Windows/Fonts/consola.ttf"] if (mono and bold)
        else ["C:/Windows/Fonts/consola.ttf"] if mono
        else ["C:/Windows/Fonts/segoeuib.ttf", "C:/Windows/Fonts/arialbd.ttf"] if bold
        else ["C:/Windows/Fonts/segoeui.ttf", "C:/Windows/Fonts/arial.ttf"]
    )
    for p in cands:
        if pathlib.Path(p).exists():
            return ImageFont.truetype(p, size)
    return ImageFont.load_default()


def main() -> None:
    hk = json.loads(HKUDS_JSON.read_text(encoding="utf-8"))

    # Re-score HKUDS LLM prompt predictions against finalized v1.1 (10 bps Track 2 + pre-2024 Track 3) keys!
    k2 = json.loads((ROOT / "build" / "tradebench_v1" / "live_recent_private_key.json").read_text(encoding="utf-8"))["keys"]
    d2 = json.loads((ROOT / "build" / "tradebench_v1" / "hkuds_live63_gemini_helium.json").read_text(encoding="utf-8"))
    hk_llm_t2 = sl2._eval_preds(d2["display_name"], d2["family"], k2, sl2._parse_preds(d2["predictions"]))

    k3 = json.loads((ROOT / "build" / "tradebench_v1" / "tradebench_v1_private_key.json").read_text(encoding="utf-8"))["keys"]
    d3 = json.loads((ROOT / "build" / "tradebench_v1" / "hkuds_track3_gemini_helium.json").read_text(encoding="utf-8"))
    hk_llm_t3, *_ = sv1.score_predictions(d3["display_name"], d3["family"], d3["predictions"], k3, d3["total_latency_ms"], d3["params"], d3["cost"], False)

    t2_rep = json.loads((ROOT / "docs" / "releases" / "tradebench_v1_live63_leaderboard.json").read_text(encoding="utf-8"))["rows"]
    t3_rep = json.loads((ROOT / "docs" / "releases" / "tradebench_v1_gauntlet_report.json").read_text(encoding="utf-8"))["rows_ranked_by_entries_1x"]

    hel_t2 = next(r for r in t2_rep if "Gemini Helium" in r["model"])
    tal_t2 = next(r for r in t2_rep if "Talyon" in r["model"])
    hel_t3 = next(r for r in t3_rep if "Gemini Helium" in r["model"])
    tal_t3 = next(r for r in t3_rep if "Talyon" in r["model"])

    summary = {
        "hkuds_llm_t2_63": hk_llm_t2["all_63_items"],
        "hkuds_llm_t2_unseen39": hk_llm_t2["unseen_39_items"],
        "hkuds_llm_t3": {k: hk_llm_t3[k] for k in ("entries_taken", "entry_net_r_1x", "entry_net_r_2x", "entry_pf_1x", "exit_alpha_r", "exit_acc_pct", "agentic_score")},
        "bare_helium_t2_63": hel_t2["all_63_items"],
        "talyon_v92_t2_63": tal_t2["all_63_items"],
        "bare_helium_t3": {k: hel_t3[k] for k in ("entry_net_r_1x", "exit_alpha_r", "agentic_score")},
        "talyon_pre2024_t3": {k: tal_t3[k] for k in ("entry_net_r_1x", "exit_alpha_r", "agentic_score")},
    }
    OUT_SUMMARY.write_text(json.dumps(summary, indent=2), encoding="utf-8")

    W, H = 1600, 900
    BG = (7, 10, 15)
    CARD = (13, 18, 26)
    RAISED = (19, 27, 39)
    BORDER = (30, 41, 59)
    TXT = (237, 242, 247)
    MUTED = (148, 163, 184)
    GOLD = (217, 164, 65)
    GREEN = (16, 185, 129)
    BLUE = (59, 130, 246)
    RED = (244, 63, 94)
    PURPLE = (168, 85, 247)

    img = Image.new("RGB", (W, H), BG)
    dr = ImageDraw.Draw(img)

    f_h1 = _font(32, bold=True)
    f_sub = _font(16)
    f_ct = _font(18, bold=True)
    f_csub = _font(13)
    f_lbl = _font(14, bold=True)
    f_val = _font(14, bold=True, mono=True)
    f_sm = _font(12, mono=True)
    f_foot = _font(13)

    # Top Header
    dr.text((44, 24), "HKUDS/AI-Trader (Dec 2026 Refactor)  vs.  Talyon-TradeBench v1.1", fill=TXT, font=f_h1)
    dr.text((44, 66), "Independent, Zero-Leakage Next-Bar-Open Evaluation  ·  Home Turf (102 Nasdaq-100 60m)  ·  Global Ticks (110.3M)  ·  Blind LLM Harness", fill=MUTED, font=f_sub)
    dr.rectangle((44, 96, W - 44, 99), fill=GOLD)

    # Helper to draw diverging bar panel
    def draw_panel_bars(x0, y0, x1, y1, title, subtitle, items, min_v, max_v):
        dr.rounded_rectangle((x0, y0, x1, y1), radius=14, fill=CARD, outline=BORDER, width=2)
        dr.text((x0 + 20, y0 + 14), title, fill=TXT, font=f_ct)
        dr.text((x0 + 20, y0 + 38), subtitle, fill=MUTED, font=f_csub)

        plot_l = x0 + 225
        plot_r = x1 - 76
        plot_w = plot_r - plot_l
        span = max_v - min_v
        zx = plot_l + ((0.0 - min_v) / span) * plot_w

        top_y = y0 + 70
        row_h = (y1 - top_y - 26) / len(items)
        # Zero line
        dr.line((zx, top_y - 4, zx, y1 - 24), fill=(100, 116, 139), width=2)
        dr.text((zx - 10, y1 - 21), "0R", fill=MUTED, font=f_sm)

        for i, (lbl, val, col) in enumerate(items):
            cy = top_y + i * row_h
            bar_y0 = cy + 4
            bar_y1 = cy + row_h - 8
            # Right-aligned label
            tw = dr.textlength(lbl, font=f_lbl)
            dr.text((plot_l - tw - 12, cy + 4), lbl, fill=TXT, font=f_lbl)
            vx = plot_l + ((max(min_v, min(max_v, val)) - min_v) / span) * plot_w
            bx0, bx1 = (min(zx, vx), max(zx, vx))
            if bx1 - bx0 < 3:
                bx1 = bx0 + 3
            dr.rounded_rectangle((bx0, bar_y0, bx1, bar_y1), radius=4, fill=col)
            vtxt = f"{val:+.1f}R"
            if val >= 0:
                dr.text((bx1 + 7, cy + 4), vtxt, fill=col, font=f_val)
            else:
                vtw = dr.textlength(vtxt, font=f_val)
                if bx0 - vtw - 7 > plot_l + 2:
                    dr.text((bx0 - vtw - 7, cy + 4), vtxt, fill=col, font=f_val)
                else:
                    dr.text((bx1 + 7, cy + 4), vtxt, fill=col, font=f_val)

    # Panel A (Top-Left): HKUDS Home Turf (102 Nasdaq-100 60m Stocks)
    ndq = hk["hkuds_home_turf_nasdaq100_daily"]["strategies"]
    p1_items = [
        ("HKUDS Momentum [L/S]", ndq["HKUDS AI-Trader: Momentum (20, +5%/-2%) [L/S]"]["net_r_1x"], GREEN),
        ("HKUDS Momentum [Long]", ndq["HKUDS AI-Trader: Momentum (20, +5%/-2%) [Long-Only (Verbatim)]"]["net_r_1x"], GREEN),
        ("HKUDS MeanRev [L/S]", ndq["HKUDS AI-Trader: MeanReversion (20, ±5%) [L/S]"]["net_r_1x"], GREEN),
        ("HKUDS Bollinger [Long]", ndq["HKUDS AI-Trader: Bollinger (20, 2σ) [Long-Only (Verbatim)]"]["net_r_1x"], GREEN),
        ("HKUDS RSI-14 [L/S]", ndq["HKUDS AI-Trader: RSI-14 (30/70) [L/S]"]["net_r_1x"], GREEN),
        ("HKUDS SMA 10/30 [Long]", ndq["HKUDS AI-Trader: SMA Crossover (10/30) [Long-Only (Verbatim)]"]["net_r_1x"], RED),
        ("HKUDS MACD [Long]", ndq["HKUDS AI-Trader: MACD (12/26/9) [Long-Only (Verbatim)]"]["net_r_1x"], RED),
        ("Talyon v9.2 (Zero-Shot)", ndq["Talyon Standalone Edge v9.2 (5.5K Zero-Shot)"]["net_r_1x"], GOLD),
    ]
    draw_panel_bars(
        44, 118, 786, 516,
        "A. HKUDS Home Turf: 102 Nasdaq-100 60m Stocks (5 bps)",
        "Purged next-bar-open Net R (1×). HKUDS Momentum (+52.7R) & MeanRev (+27.0R) win cleanly.",
        p1_items, -65.0, 65.0,
    )

    # Panel B (Top-Right): Track 2 Global Multi-Asset Real Ticks (110.3M)
    t2 = hk["track2_nov2026_110m_ticks"]["all_21_markets"]
    p2_items = [
        ("Talyon v9.2 (5.5K Edge)", t2["Talyon Standalone Edge v9.2 (5.5K)"]["net_r_1x"], GOLD),
        ("Always WAIT", 0.0, (100, 116, 139)),
        ("HKUDS MeanRev (2t)", t2["HKUDS AI-Trader: MeanReversion (20, ±5%) [L/S]"]["net_r_1x"], RED),
        ("HKUDS Momentum [L/S]", t2["HKUDS AI-Trader: Momentum (20, +5%/-2%) [L/S]"]["net_r_1x"], RED),
        ("HKUDS SMA 10/30 [Long]", t2["HKUDS AI-Trader: SMA Crossover (10/30) [Long-Only (Verbatim)]"]["net_r_1x"], RED),
        ("HKUDS RSI-14 [Long]", t2["HKUDS AI-Trader: RSI-14 (30/70) [Long-Only (Verbatim)]"]["net_r_1x"], RED),
        ("HKUDS Bollinger [Long]", t2["HKUDS AI-Trader: Bollinger (20, 2σ) [Long-Only (Verbatim)]"]["net_r_1x"], RED),
        ("HKUDS MACD [Long]", t2["HKUDS AI-Trader: MACD (12/26/9) [Long-Only (Verbatim)]"]["net_r_1x"], RED),
    ]
    draw_panel_bars(
        814, 118, 1556, 516,
        "B. Global Real Ticks: 21 FX/Crypto/Metal/Idx Markets (110.3M)",
        "Purged next-bar-open Net R (1×, 10bps Binance). Fixed TA rules bleed on M15 multi-asset ticks.",
        p2_items, -275.0, 65.0,
    )

    # Panel C (Bottom Full-Width): Clean Structured Scorecard Table for Blind LLM Prompt Harness!
    x0, y0, x1, y1 = 44, 536, 1556, 842
    dr.rounded_rectangle((x0, y0, x1, y1), radius=14, fill=CARD, outline=BORDER, width=2)
    dr.text((x0 + 20, y0 + 14), "C. Blind LLM Agent Prompt Evaluation  (Zero-Contamination · Unmixed Track 2 & Track 3 Scores)", fill=TXT, font=f_ct)
    dr.text((x0 + 20, y0 + 38), "Apples-to-apples blind JSON pack test comparing HKUDS/AI-Trader's refactored agent prompt (Gemini Helium) vs. bare Gemini Helium & Pre-2024 Talyon v9.2", fill=MUTED, font=f_csub)

    cols = [
        ("Model / Agent Harness", 24, 410),
        ("Track 2 (63 Ticks 1×)", 440, 210),
        ("Track 2 (Unseen-39)", 655, 195),
        ("Track 3A (120 Entries)", 855, 210),
        ("Track 3B (80 Exits)", 1070, 195),
        ("Track 3C (24 Traps)", 1270, 210),
    ]
    hy = y0 + 74
    dr.rounded_rectangle((x0 + 18, hy, x1 - 18, hy + 36), radius=8, fill=RAISED, outline=BORDER)
    for clbl, cx, _ in cols:
        dr.text((x0 + cx, hy + 9), clbl, fill=MUTED, font=f_lbl)

    table_rows = [
        (
            "HKUDS/AI-Trader Prompt (Gemini Helium)", PURPLE,
            f"{hk_llm_t2['all_63_items']['net_r_1x']:+.2f}R ({hk_llm_t2['all_63_items']['trades']}t)",
            f"{hk_llm_t2['unseen_39_items']['net_r_1x']:+.2f}R",
            f"{hk_llm_t3['entry_net_r_1x']:+.2f}R ({hk_llm_t3['entries_taken']}t)",
            f"{hk_llm_t3['exit_alpha_r']:+.2f}R ({hk_llm_t3['exit_acc_pct']:.0f}%)",
            f"{hk_llm_t3['agentic_score']:.1f} / 100",
        ),
        (
            "Bare Google Gemini Helium (No Harness)", BLUE,
            f"{hel_t2['all_63_items']['net_r_1x']:+.2f}R ({hel_t2['all_63_items']['trades']}t)",
            f"{hel_t2['unseen_39_items']['net_r_1x']:+.2f}R",
            f"{hel_t3['entry_net_r_1x']:+.2f}R ({hel_t3['entries_taken']}t)",
            f"{hel_t3['exit_alpha_r']:+.2f}R ({hel_t3['exit_acc_pct']:.0f}%)",
            f"{hel_t3['agentic_score']:.1f} / 100",
        ),
        (
            "Talyon v9.2 (5.5K Pre-2024 + TradeLM, $0)", GOLD,
            f"{tal_t2['all_63_items']['net_r_1x']:+.2f}R ({tal_t2['all_63_items']['trades']}t)",
            f"{tal_t2['unseen_39_items']['net_r_1x']:+.2f}R",
            f"{tal_t3['entry_net_r_1x']:+.2f}R ({tal_t3['entries_taken']}t)",
            f"{tal_t3['exit_alpha_r']:+.2f}R ({tal_t3['exit_acc_pct']:.0f}%)",
            f"{tal_t3['agentic_score']:.1f} / 100",
        ),
    ]

    for idx, (mname, dot_col, c1, c2, c3, c4, c5) in enumerate(table_rows):
        ry = hy + 46 + idx * 46
        if idx > 0:
            dr.line((x0 + 22, ry - 8, x1 - 22, ry - 8), fill=BORDER, width=1)
        dr.ellipse((x0 + 24, ry + 7, x0 + 36, ry + 19), fill=dot_col)
        dr.text((x0 + 46, ry + 4), mname, fill=TXT, font=f_lbl)
        for ci, val_s in enumerate([c1, c2, c3, c4, c5], start=1):
            _, cx, _ = cols[ci]
            vcol = GREEN if val_s.startswith("+") or val_s.startswith("100") else (RED if val_s.startswith("-") else TXT)
            dr.text((x0 + cx, ry + 4), val_s, fill=vcol, font=f_val)

    # Takeaway Strip inside Panel C
    dr.text(
        (x0 + 22, y1 - 30),
        "Verdict: HKUDS's Momentum/MeanRev excel on hourly Nasdaq-100 equities & its LLM prompt scores 100/100 on prose traps, while global M15 ticks break fixed TA rules.",
        fill=GOLD, font=f_lbl,
    )

    # Mandatory Risk & AI Honesty Footer
    dr.text(
        (44, 862),
        "Talyon-TradeBench v1.1 (MIT · github.com/Jordan-Hall/talyon-tradebench)  ·  RISK NOTICE: Simulated/OOS benchmark results never guarantee future profit; any AI model can fail in live markets.",
        fill=MUTED, font=f_foot,
    )

    OUT_PNG.parent.mkdir(parents=True, exist_ok=True)
    img.save(OUT_PNG, "PNG")
    print(f"Rendered HKUDS/AI-Trader comparison card -> {OUT_PNG}")
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()
