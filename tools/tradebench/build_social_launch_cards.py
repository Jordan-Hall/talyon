#!/usr/bin/env python3
"""Generate 4 keynote-grade 1600x900 Widescreen Launch Cards for X / Twitter & Web
(OpenAI / Anthropic / Linear release craft) directly from verified Talyon-TradeBench v1.0 JSON reports.
Big mobile-readable typography, bold SVG charts, flat Talyon SVG logo, unified Talyon entry,
brutal honesty (wins AND losses), and mandatory risk disclaimer."""
from __future__ import annotations

import json
import math
import pathlib

ROOT = pathlib.Path(__file__).resolve().parents[2]
REL = ROOT / "docs" / "releases"
OUT_DIR = REL / "social_cards"

FLAT_LOGO_SVG = (
    '<svg width="38" height="38" viewBox="0 0 100 100" xmlns="http://www.w3.org/2000/svg">'
    '<rect width="100" height="100" rx="22" fill="#0B0F14" stroke="#D9A441" stroke-opacity="0.45" stroke-width="3.5"/>'
    '<g transform="translate(20 20) scale(0.6)">'
    '<path fill="#E8ECF1" fill-rule="evenodd" d="M1 3L36 15.5V39C36 54 28.5 66 15 75C21.5 48 16.5 23 1 3ZM15 23C18 33 25 39 36 39V32Z"/>'
    '<path fill="#E8ECF1" fill-rule="evenodd" transform="matrix(-1 0 0 1 100 0)" d="M1 3L36 15.5V39C36 54 28.5 66 15 75C21.5 48 16.5 23 1 3ZM15 23C18 33 25 39 36 39V32Z"/>'
    '<path fill="#D9A441" d="M41 17.5L50 22.5L59 17.5V56C59 73 55.5 87 50 98C44.5 87 41 73 41 56Z"/>'
    '</g></svg>'
)

BASE_CSS = """
* { box-sizing: border-box; margin: 0; padding: 0; }
body {
  width: 1600px; height: 900px; overflow: hidden;
  background: #06090E; color: #F1F5F9;
  font-family: 'Inter', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif;
  -webkit-font-smoothing: antialiased;
}
.canvas {
  width: 1600px; height: 900px; padding: 42px 56px 32px;
  display: flex; flex-direction: column; justify-content: space-between;
  background:
    radial-gradient(880px 460px at 14% -6%, rgba(217,164,65,0.13), transparent 65%),
    radial-gradient(820px 460px at 88% 8%, rgba(59,130,246,0.12), transparent 65%),
    radial-gradient(720px 360px at 50% 104%, rgba(16,185,129,0.08), transparent 65%),
    radial-gradient(rgba(148,163,184,0.10) 1px, transparent 1px),
    #06090E;
  background-size: 100% 100%, 100% 100%, 100% 100%, 28px 28px, 100% 100%;
}
.topbar { display: flex; align-items: center; justify-content: space-between; }
.brand { display: flex; align-items: center; gap: 14px; font-size: 21px; font-weight: 800; letter-spacing: -0.02em; color: #E2E8F0; }
.tag {
  font-family: ui-monospace, 'Cascadia Code', 'JetBrains Mono', monospace;
  font-size: 13.5px; font-weight: 700; padding: 7px 16px; border-radius: 999px;
  color: #10B981; background: rgba(16,185,129,0.12); border: 1px solid rgba(16,185,129,0.36);
}
.tag-gold { color: #D9A441; background: rgba(217,164,65,0.13); border-color: rgba(217,164,65,0.38); }
.tag-red { color: #FB7185; background: rgba(244,63,94,0.13); border-color: rgba(244,63,94,0.38); }
h1 { font-size: 46px; font-weight: 800; letter-spacing: -0.032em; line-height: 1.07; margin-top: 14px; }
.lead { font-size: 19.5px; color: #94A3B8; margin-top: 8px; max-width: 1420px; line-height: 1.38; }
.grid-2 { display: grid; grid-template-columns: 1fr 1fr; gap: 24px; margin-top: 22px; flex: 1; min-height: 0; }
.grid-3 { display: grid; grid-template-columns: repeat(3, 1fr); gap: 20px; margin-top: 22px; flex: 1; min-height: 0; }
.panel {
  background: rgba(13, 18, 28, 0.92); border: 1px solid #1F2B3E; border-radius: 20px;
  padding: 24px 28px; display: flex; flex-direction: column; overflow: hidden;
  box-shadow: 0 22px 54px rgba(0,0,0,0.42);
}
.panel-h { font-size: 19px; font-weight: 800; letter-spacing: -0.015em; margin-bottom: 4px; color: #F8FAFC; }
.panel-s { font-size: 13.5px; color: #8E9BAE; margin-bottom: 14px; font-family: ui-monospace, monospace; }
.mono { font-family: ui-monospace, 'Cascadia Code', 'JetBrains Mono', monospace; font-variant-numeric: tabular-nums; }
.pos { color: #10B981; font-weight: 800; }
.neg { color: #FB7185; font-weight: 800; }
.gold { color: #D9A441; font-weight: 800; }
.blue { color: #60A5FA; font-weight: 800; }
.pill {
  display: inline-block; font-family: ui-monospace, monospace; font-size: 11px; font-weight: 800;
  padding: 4px 10px; border-radius: 999px; vertical-align: middle; letter-spacing: 0.03em;
}
.p-pass { background: rgba(16,185,129,0.14); color: #10B981; border: 1px solid rgba(16,185,129,0.34); }
.p-fail { background: rgba(244,63,94,0.14); color: #FB7185; border: 1px solid rgba(244,63,94,0.34); }
.p-gold { background: rgba(217,164,65,0.14); color: #D9A441; border: 1px solid rgba(217,164,65,0.36); }
.p-blue { background: rgba(59,130,246,0.14); color: #60A5FA; border: 1px solid rgba(59,130,246,0.34); }
.callout {
  margin-top: auto; padding: 15px 18px; border-radius: 14px;
  background: rgba(18, 25, 39, 0.96); border: 1px solid #26354D; border-left: 4px solid #D9A441;
  font-size: 14.5px; color: #CBD5E1; line-height: 1.45;
}
.callout strong { color: #F8FAFC; }
.foot {
  display: flex; align-items: center; justify-content: space-between; gap: 28px;
  border-top: 1px solid #1B2536; padding-top: 13px; margin-top: 16px;
  font-size: 12px; color: #64748B;
}
.foot-url { font-family: ui-monospace, monospace; color: #94A3B8; font-weight: 700; white-space: nowrap; }
"""


def _wrap(title: str, badge: str, h1: str, lead: str, body: str, badge_cls: str = "tag") -> str:
    return f"""<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8" /><title>{title}</title>
<style>{BASE_CSS}</style></head>
<body><div class="canvas">
  <div>
    <div class="topbar">
      <div class="brand">{FLAT_LOGO_SVG}<span>Talyon-TradeBench v1.0</span></div>
      <div class="{badge_cls}">{badge}</div>
    </div>
    <h1>{h1}</h1>
    <div class="lead">{lead}</div>
  </div>
  {body}
  <div class="foot">
    <div><strong>Risk &amp; AI Honesty Notice:</strong> Trading carries substantial risk of loss. Past, simulated, or OOS benchmark results never guarantee future profit. AI can fail during regime shifts. Use at your own risk &amp; verify all code/weights independently.</div>
    <div class="foot-url">jordan-hall.github.io/talyon-tradebench &middot; huggingface.co/talyon</div>
  </div>
</div></body></html>"""


def main() -> None:
    raise SystemExit("The scores written into these posts are from v1.0 and were withdrawn (see tradebench_v1_2_correction.json). "
                     "Rewrite the copy from the current reports before building it again.")
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    seq = json.loads((REL / "tradebench_v1_sequential_report.json").read_text(encoding="utf-8"))
    live = json.loads((REL / "tradebench_v1_live_nov2026_report.json").read_text(encoding="utf-8"))
    gaunt = json.loads((REL / "tradebench_v1_gauntlet_report.json").read_text(encoding="utf-8"))
    l63 = json.loads((REL / "tradebench_v1_live63_leaderboard.json").read_text(encoding="utf-8"))
    wf6 = json.loads((REL / "tradebench_v1_wf6yr_report.json").read_text(encoding="utf-8"))

    # --- CARD 1: HERO 6-TRACK HONEST OVERVIEW (KEYNOTE GRID) ---
    t1a_g = seq["track_1a_daily_45markets"]["oos_2021_2026"]["baselines"]["HistGBDT_LightGBM_16f_OOS"]
    t1a_t = seq["track_1a_daily_45markets"]["oos_2021_2026"]["talyon_stages"]["distilled_standalone"]
    t1b_l = seq["track_1b_tick_fx_h1"]["locked_holdout_2024_2026"]["baselines"]["Logistic_16f_OOS"]
    t1b_t = seq["track_1b_tick_fx_h1"]["oos_2021_2026"]["talyon_stages"]["distilled_standalone"]
    t2_c8 = live["full_tape_sequential"]["core_8"]["strategies"]["Talyon_Standalone_Edge"]
    t2_u13 = live["full_tape_sequential"]["unseen_zero_shot_13"]["strategies"]["Talyon_Standalone_Edge"]
    t3_t = gaunt["leaderboard"][0]
    t4_t = wf6["rows"][0]
    t4_c = wf6["rows"][1]

    cards_6 = [
        ("TRACK 1A · DAILY MACRO (45 MKTS)", f"HistGBDT {t1a_g['net_r_1x']:+.1f}R", "blue",
         f"Talyon 5.5K Edge: {t1a_t['net_r_1x']:+.1f}R (Sharpe {t1a_t['sharpe_ann']:+.2f})",
         "Trees beat our 5.5K MLP on daily tabular bars — published openly.", "p-blue", "GBDT LEADS"),
        ("TRACK 1B · 873.7M REAL FX TICKS", f"Logistic {t1b_l['net_r_1x']:+.1f}R", "neg",
         f"Talyon Edge: {t1b_t['net_r_1x']:+.1f}R (vs Buy&Hold -1,447R)",
         "Every active neural/GBDT/TA rule loses 1× FX spread without session gating.", "p-fail", "ALL ACTIVE NEGATIVE"),
        ("TRACK 2 · 110.3M NOV 2026 TICKS", f"Core-8 {t2_c8['net_r_1x']:+.2f}R", "gold",
         f"Unseen-13: {t2_u13['net_r_1x']:+.2f}R · 63-Pack: Gemini Helium +2.32R",
         "Talyon only positive model on full 21-mkt tape (+4.44R); loses on exotics.", "p-gold", "SPLIT LEAD"),
        ("TRACK 3 · 224-ITEM BLIND GAUNTLET", f"Talyon {t3_t['quant_score']:.1f} Quant", "pos",
         f"+14.62R entries ($0, 14.7ms) · 6 Gemini LLMs tie 100 vs 70 Agentic",
         "Only positive model on 200T total R (+3.36R); LLMs sweep English traps.", "p-pass", "TALYON QUANT #1"),
        ("TRACK 4 · 6-YR WALK-FORWARD", f"Master RL {t4_t['net_r_1x']:+.2f}R", "pos",
         f"2× Stress: {t4_t['net_r_2x']:+.2f}R · #2 Gemini 4 Carbon {t4_c['net_r_1x']:+.2f}R (PF 1.68)",
         "300 strictly unseen bars (2021–2026) across all 6 Google Gemini models.", "p-pass", "TALYON NET R #1"),
        ("TRACK 6 · REAL RETAIL BROKER", "7 / 7 PASS (0 MC)", "blue",
         "Guard OFF: 6/7 FAIL · #1 Gross ROI: Gemini 4 Carbon (+8.1% / +7.5%)",
         "Empirical spreads, 17:00 EST swaps (Wed 3×) & permanent 50% stop-out.", "p-blue", "CARBON GROSS #1"),
    ]
    c1_body = '<div class="grid-3">' + "".join(
        f'<div class="panel" style="padding:22px 24px;">'
        f'<div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:10px;gap:8px;">'
        f'<span class="mono" style="font-size:11.5px;color:#7F8FA6;font-weight:700">{trk}</span>'
        f'<span class="pill {pcls}">{ptxt}</span></div>'
        f'<div class="mono {vcls}" style="font-size:31px;letter-spacing:-0.03em;margin-bottom:8px">{big_v}</div>'
        f'<div class="mono" style="font-size:13px;color:#E2E8F0;margin-bottom:10px;line-height:1.38">{sub_s}</div>'
        f'<div style="font-size:14px;color:#94A3B8;margin-top:auto;line-height:1.42">{note}</div></div>'
        for trk, big_v, vcls, sub_s, note, pcls, ptxt in cards_6
    ) + '</div>'
    (OUT_DIR / "01_tradebench_v1_hero.html").write_text(_wrap(
        "Talyon-TradeBench v1.0 Overview",
        "OPEN SOURCE · 3-ROUND PEER REVIEWED · 28/28 SHA-256 · 0.00e+00 LEAKAGE",
        'Introducing <span class="gold">Talyon-TradeBench v1.0</span>',
        "An open, SWE-bench-style, zero-leakage trading AI benchmark across 984M+ real market ticks — publishing every track where our own model wins AND where it loses.",
        c1_body,
    ), encoding="utf-8")

    # --- CARD 2: TRACK 3 DIVERGING ENTRY BAR CHART + BIG GOLDEN ZONE (ZERO OVERLAP!) ---
    rows_e = sorted(gaunt["leaderboard"], key=lambda r: r["entry_net_r_1x"], reverse=True)
    W2, H2 = 660, 445
    z2 = 278
    sc2 = 20.5
    bars_svg = f'<line x1="{z2}" y1="10" x2="{z2}" y2="{H2-24}" stroke="#334155" stroke-width="2"/>'
    bars_svg += f'<text x="{z2}" y="{H2-4}" fill="#64748B" font-size="13" font-family="monospace" text-anchor="middle">0.0R</text>'
    for i, r in enumerate(rows_e):
        y = 18 + i * 58
        v = r["entry_net_r_1x"]
        nm = r["model"].replace("Google ", "").split(" (")[0]
        is_tal = "Talyon" in nm
        bw = max(5.0, abs(v) * sc2)
        bx = z2 if v >= 0 else z2 - bw
        col = "#D9A441" if is_tal else ("#10B981" if v >= 0 else "#F43F5E")
        lx = (z2 + bw + 10) if v >= 0 else (z2 - bw - 10)
        anc = "start" if v >= 0 else "end"
        bars_svg += (
            f'<text x="0" y="{y+24}" fill="{"#F8FAFC" if is_tal else "#CBD5E1"}" font-size="15" font-weight="{"800" if is_tal else "600"}">{nm}</text>'
            f'<rect x="{bx:.1f}" y="{y+6}" width="{bw:.1f}" height="26" rx="6" fill="{col}"/>'
            f'<text x="{lx:.1f}" y="{y+24}" fill="{col}" font-size="14" font-family="monospace" font-weight="800" text-anchor="{anc}">{v:+.2f}R</text>'
        )

    W, H, pl, pr, pt, pb = 660, 445, 58, 28, 26, 56
    xm = lambda c: pl + ((math.log10(c) - math.log10(0.04)) / (math.log10(280) - math.log10(0.04))) * (W - pl - pr)
    ym = lambda q: H - pb - (q / 38.0) * (H - pt - pb)
    gz_svg = (
        f'<defs><radialGradient id="gzx" cx="30%" cy="30%" r="75%"><stop offset="0%" stop-color="#10B981" stop-opacity="0.22"/><stop offset="100%" stop-color="#10B981" stop-opacity="0.03"/></radialGradient></defs>'
        f'<rect x="{xm(0.04):.1f}" y="{ym(36):.1f}" width="{xm(3.2)-xm(0.04):.1f}" height="{ym(16)-ym(36):.1f}" rx="14" fill="url(#gzx)" stroke="#10B981" stroke-opacity="0.55" stroke-width="1.8" stroke-dasharray="7 4"/>'
        f'<text x="{xm(0.04)+14:.1f}" y="{ym(36)+24:.1f}" fill="#10B981" font-size="12" font-family="monospace" font-weight="800">GOLDEN ZONE · LOW COST + QUANT ALPHA</text>'
    )
    for v in (0, 10, 20, 30):
        gz_svg += f'<line x1="{pl}" y1="{ym(v):.1f}" x2="{W-pr}" y2="{ym(v):.1f}" stroke="#1B2638"/><text x="{pl-10}" y="{ym(v)+5:.1f}" fill="#7F8FA6" font-size="13" font-family="monospace" text-anchor="end">{v}</text>'
    for c in (0.1, 1, 10, 100):
        gz_svg += f'<line x1="{xm(c):.1f}" y1="{pt}" x2="{xm(c):.1f}" y2="{H-pb}" stroke="#141E2D"/><text x="{xm(c):.1f}" y="{H-pb+24:.1f}" fill="#7F8FA6" font-size="13" font-family="monospace" text-anchor="middle">${c}</text>'
    gz_svg += f'<text x="{W/2:.1f}" y="{H-8}" fill="#94A3B8" font-size="14" font-weight="600" text-anchor="middle">Est. Cost per 50,000 Live Bar Scans (USD · Log Scale)</text>'
    gz_svg += f'<text x="16" y="{H/2:.1f}" fill="#94A3B8" font-size="14" font-weight="600" text-anchor="middle" transform="rotate(-90 16 {H/2:.1f})">Quant Score (0.0R = 0)</text>'

    tx0, ty0 = xm(0.10), ym(29.5)
    gz_svg += (
        f'<circle cx="{tx0:.1f}" cy="{ty0:.1f}" r="22" fill="#D9A441" fill-opacity="0.22"/>'
        f'<circle cx="{tx0:.1f}" cy="{ty0:.1f}" r="11" fill="#D9A441" stroke="#06090E" stroke-width="2.5"/>'
        f'<text x="{tx0+20:.1f}" y="{ty0-2:.1f}" fill="#F8FAFC" font-size="15.5" font-weight="800">Talyon v9.2 (Unified)</text>'
        f'<text x="{tx0+20:.1f}" y="{ty0+17:.1f}" fill="#D9A441" font-size="12" font-family="monospace" font-weight="700">$0 local / ~$0.10 hosted</text>'
        f'<text x="{tx0+20:.1f}" y="{ty0+34:.1f}" fill="#10B981" font-size="12" font-family="monospace" font-weight="800">14.7ms · Quant 29.5 (#1)</text>'
    )
    for lbl, c, q, col, lx, ly in [
        ("Gemini Helium ($11.75 · Q 3.2)", 11.75, 3.2, "#10B981", 368, 210),
        ("Gemini 4 Hydrogen ($11.75 · Q 0.0)", 11.75, 0.0, "#3B82F6", 368, 242),
        ("Orchestrator Neon & Carbon ($15)", 15.0, 0.0, "#A855F7", 368, 274),
        ("Gemini 4 Carbon & Neon ($97.50)", 97.5, 0.0, "#FB7185", 368, 306),
    ]:
        cx, cy = xm(c), ym(q)
        gz_svg += (
            f'<line x1="{cx:.1f}" y1="{cy:.1f}" x2="{lx-8:.1f}" y2="{ly-4:.1f}" stroke="{col}" stroke-opacity="0.5" stroke-width="1.3" stroke-dasharray="3 3"/>'
            f'<circle cx="{cx:.1f}" cy="{cy:.1f}" r="7.5" fill="{col}" stroke="#06090E" stroke-width="2"/>'
            f'<text x="{lx:.1f}" y="{ly:.1f}" fill="{col}" font-size="12.5" font-family="monospace" font-weight="700">{lbl}</text>'
        )

    c2_body = f"""<div class="grid-2">
      <div class="panel">
        <div class="panel-h">120 Shuffled Blind Entries (Post-Spread 1× R)</div>
        <div class="panel-s">TALYON ALSO +13.51R AT 2× SPREADS · ONLY POSITIVE ON 200T TOTAL R (+3.36R)</div>
        <svg viewBox="0 0 {W2} {H2}" style="width:100%;height:auto;margin-top:4px">{bars_svg}</svg>
      </div>
      <div class="panel">
        <div class="panel-h">Cost-vs-Quant Frontier ("The Golden Zone")</div>
        <div class="panel-s">ONE UNIFIED TALYON ENTRY VS 6 FRONTIER GOOGLE GEMINI CLOUD MODELS</div>
        <svg viewBox="0 0 {W} {H}" style="width:100%;height:auto;margin-top:4px">{gz_svg}</svg>
      </div>
    </div>"""
    (OUT_DIR / "02_quant_vs_agentic_golden_zone.html").write_text(_wrap(
        "Track 3 Quant vs Agentic & Golden Zone",
        "TRACK 3 · 224 SHUFFLED BLIND ITEMS · ZERO SPEED BONUS",
        "Small Trading AI Leads Quant Alpha; Frontier LLMs Sweep Reasoning",
        "Talyon v9.2 leads blind entry alpha (+14.62R at $0 / 14.7ms) — while all 6 Google Gemini models tie 100/100 on English risk/earnings traps (vs our 2M TradeLM at 70/100).",
        c2_body, "tag tag-gold",
    ), encoding="utf-8")

    # --- CARD 3: TRACK 2 LIVE 110.3M REAL TICKS (BOLD VISUAL BARS BOTH SIDES!) ---
    c8 = live["full_tape_sequential"]["core_8"]["strategies"]
    t2_left = [
        ("Talyon Standalone (22 KB)", c8["Talyon_Standalone_Edge"]["net_r_1x"], "#10B981", "+3.68R even at 2× spreads"),
        ("Always SELL", c8["Always_SELL"]["net_r_1x"], "#64748B", "Naive short baseline"),
        ("Classical EMA-20 Trend", c8["EMA20_Trend"]["net_r_1x"], "#F59E0B", "Trend-following baseline"),
        ("Classical RSI-14 MeanRev", c8["RSI14_MeanRev"]["net_r_1x"], "#FB7185", "Mean-reversion baseline"),
        ("Always BUY (Buy & Hold)", c8["Always_BUY_BuyAndHold"]["net_r_1x"], "#F43F5E", "Passive long baseline"),
    ]
    WL, HL = 660, 340
    zl, scl = 550, 1.55
    svg_l = f'<line x1="{zl}" y1="8" x2="{zl}" y2="{HL-22}" stroke="#334155" stroke-width="2"/>'
    svg_l += f'<text x="{zl}" y="{HL-4}" fill="#64748B" font-size="12" font-family="monospace" text-anchor="middle">0.0R</text>'
    for i, (nm, val, col, sub) in enumerate(t2_left):
        y = 14 + i * 62
        bw = min(245.0, max(8.0, abs(val) * scl))
        bx = zl if val >= 0 else zl - bw
        lx = (zl + bw + 10) if val >= 0 else (zl - bw - 10)
        anc = "start" if val >= 0 else "end"
        svg_l += (
            f'<text x="0" y="{y+20}" fill="#F1F5F9" font-size="14.5" font-weight="700">{nm}</text>'
            f'<text x="0" y="{y+38}" fill="#7F8FA6" font-size="11.5">{sub}</text>'
            f'<rect x="{bx:.1f}" y="{y+10}" width="{bw:.1f}" height="26" rx="6" fill="{col}"/>'
            f'<text x="{lx:.1f}" y="{y+28}" fill="{col}" font-size="13.5" font-family="monospace" font-weight="800" text-anchor="{anc}">{val:+.2f}R</text>'
        )

    # Right panel: 63-item AI snapshot pack diverging bar chart (8 AI models only — super crisp!)
    ai_63 = [r for r in l63["rows"] if not r["model"].startswith("Baseline:")]
    ai_63.sort(key=lambda r: r["all_21"]["net_r_1x"], reverse=True)
    WR, HR = 660, 445
    zr, scr = 465, 34.0
    svg_r = f'<line x1="{zr}" y1="8" x2="{zr}" y2="{HR-22}" stroke="#334155" stroke-width="2"/>'
    svg_r += f'<text x="{zr}" y="{HR-4}" fill="#64748B" font-size="12" font-family="monospace" text-anchor="middle">0.0R</text>'
    for i, r in enumerate(ai_63[:8]):
        y = 14 + i * 52
        v = r["all_21"]["net_r_1x"]
        nm = r["model"].replace("Google ", "").replace(" (Local Open-Weight)", " (Local)").replace(" (22 KB, zero wrapper)", " (22 KB)")
        is_tal = "Talyon" in nm
        bw = min(190.0, max(5.0, abs(v) * scr))
        bx = zr if v >= 0 else zr - bw
        col = "#D9A441" if is_tal else ("#10B981" if v >= 0 else "#FB7185")
        lx = (zr + bw + 10) if v >= 0 else (zr - bw - 10)
        anc = "start" if v >= 0 else "end"
        svg_r += (
            f'<text x="0" y="{y+22}" fill="{"#F8FAFC" if is_tal else "#CBD5E1"}" font-size="14" font-weight="{"800" if is_tal else "600"}">{nm}</text>'
            f'<rect x="{bx:.1f}" y="{y+6}" width="{bw:.1f}" height="24" rx="6" fill="{col}"/>'
            f'<text x="{lx:.1f}" y="{y+23}" fill="{col}" font-size="13.5" font-family="monospace" font-weight="800" text-anchor="{anc}">{v:+.2f}R</text>'
        )

    c3_body = f"""<div class="grid-2">
      <div class="panel">
        <div class="panel-h">Full Continuous Tape · Core-8 (484 Trades, Sharpe +3.66)</div>
        <div class="panel-s">ALL-21 COMBINED: +4.44R (995t, p&le;0.0065) · UNSEEN-13: -18.71R</div>
        <svg viewBox="0 0 {WL} {HL}" style="width:100%;height:auto">{svg_l}</svg>
        <div class="callout" style="border-left-color:#FB7185;margin-top:12px;">
          <strong>Full Honesty Split:</strong> Talyon Edge is the only positive model on Core-8 &amp; All-21, yet still lost <strong>&minus;18.71R</strong> on the 13 strictly unseen FX exotics &amp; altcoins (still beating Buy&amp;Hold &minus;435R, p=0.0000).
        </div>
      </div>
      <div class="panel">
        <div class="panel-h">63-Item Shuffled Blind Snapshot Pack (All 8 AI Models)</div>
        <div class="panel-s">3 UNIFORM BARS/MARKET · GEMINI HELIUM LEADS AI MODELS (+2.32R 1× / +1.29R 2×)</div>
        <svg viewBox="0 0 {WR} {HR}" style="width:100%;height:auto;margin-top:4px">{svg_r}</svg>
      </div>
    </div>"""
    (OUT_DIR / "03_live_nov2026_all_tick.html").write_text(_wrap(
        "Track 2 Synchronized Nov 2026 Real-Tick Zero-Shot",
        "TRACK 2 · 21 MARKETS · 13 STRICTLY UNSEEN · 110,349,315 REAL TICKS",
        "Post-Cutoff Real-Tick Test: Exact Bid/Ask Execution",
        "Exact synchronized UTC window (Nov 1–13, 2026) with zero look-ahead spreads. Talyon Standalone leads the full continuous tape; Google Gemini Helium leads the 63-item snapshot pack.",
        c3_body,
    ), encoding="utf-8")

    # --- CARD 4: TRACK 6 MARGIN GUARD OFF vs ON + WHERE WE LOSE (DRAMATIC VISUAL SPLIT!) ---
    c4_body = """<div class="grid-2">
      <div style="display:flex;flex-direction:column;gap:20px;">
        <div class="panel" style="flex:1;border-color:rgba(244,63,94,0.45);background:linear-gradient(180deg, rgba(244,63,94,0.11), rgba(13,18,28,0.95));">
          <div class="mono neg" style="font-size:13px;letter-spacing:0.08em;">MARGIN GUARD OFF ($500 STANDARD RETAIL)</div>
          <div class="mono neg" style="font-size:60px;letter-spacing:-0.04em;margin:8px 0 6px;line-height:1;">6 / 7 FAIL</div>
          <div style="font-size:17px;color:#E2E8F0;line-height:1.48;margin-top:6px;">
            Without pre-trade margin gating, <strong>Talyon, Gemini Neon, Helium, Carbon, Hydrogen &amp; Orch Neon</strong> all trigger Margin Calls (<code>MC_DQ</code>). Always BUY suffers 6 MCs (&minus;17.9% to &minus;42.1%).
          </div>
        </div>
        <div class="panel" style="flex:1;border-color:rgba(16,185,129,0.45);background:linear-gradient(180deg, rgba(16,185,129,0.11), rgba(13,18,28,0.95));">
          <div class="mono pos" style="font-size:13px;letter-spacing:0.08em;">SYMMETRIC MARGIN GUARD ON (IDENTICAL FOR EVERY MODEL)</div>
          <div class="mono pos" style="font-size:60px;letter-spacing:-0.04em;margin:8px 0 6px;line-height:1;">7 / 7 PASS</div>
          <div style="font-size:17px;color:#E2E8F0;line-height:1.48;margin-top:6px;">
            With identical Margin Guard rules applied to every model, <strong>all 7 AI models drop to 0 Margin Calls</strong> across Mode A (Raw ECN), Mode B (Retail Margin) &amp; Mode C (3× Flash-Crash Stress).
          </div>
        </div>
      </div>
      <div class="panel" style="justify-content:space-between;">
        <div>
          <div class="panel-h">Mode A / B / C Gross ROI ($5,000 Retail · Guard ON)</div>
          <div class="panel-s">EMPIRICAL BROKER SPREADS · 17:00 EST SWAPS (WED 3×) · PERMANENT 50% STOP-OUT</div>
          <div style="display:flex;flex-direction:column;gap:14px;margin-top:16px;">
            <div style="display:flex;justify-content:space-between;align-items:center;padding:14px 18px;border-radius:14px;background:rgba(16,185,129,0.08);border:1px solid rgba(16,185,129,0.3);">
              <div><strong style="font-size:18px;color:#F8FAFC;">#1 Gemini 4 Carbon</strong><div style="font-size:13px;color:#94A3B8;margin-top:2px;">Leads gross ROI across all 3 broker modes</div></div>
              <div class="mono pos" style="font-size:18px;text-align:right;">+8.1% / +7.5% / +3.8%</div>
            </div>
            <div style="display:flex;justify-content:space-between;align-items:center;padding:14px 18px;border-radius:14px;background:rgba(217,164,65,0.08);border:1px solid rgba(217,164,65,0.3);">
              <div><strong style="font-size:18px;color:#F8FAFC;">Talyon v9 Master RL</strong><div style="font-size:13px;color:#94A3B8;margin-top:2px;">$0 API cost · Passes Raw ECN &amp; Retail Margin (0 MC)</div></div>
              <div class="mono gold" style="font-size:18px;text-align:right;">+4.9% / +1.8% / -2.8%</div>
            </div>
            <div style="display:flex;justify-content:space-between;align-items:center;padding:14px 18px;border-radius:14px;background:rgba(15,23,42,0.75);border:1px solid #1F2B3E;">
              <div><strong style="font-size:17px;color:#CBD5E1;">Gemini 4 Hydrogen / Helium</strong><div style="font-size:13px;color:#94A3B8;margin-top:2px;">0 Margin Calls with symmetric guard</div></div>
              <div class="mono blue" style="font-size:16px;text-align:right;">+2.7% / +1.8% &middot; +1.9% / +0.5%</div>
            </div>
            <div style="display:flex;justify-content:space-between;align-items:center;padding:14px 18px;border-radius:14px;background:rgba(244,63,94,0.08);border:1px solid rgba(244,63,94,0.3);">
              <div><strong style="font-size:17px;color:#FDA4AF;">Baseline: Always BUY</strong><div style="font-size:13px;color:#94A3B8;margin-top:2px;">Fails on every broker mode (2–6 Margin Calls)</div></div>
              <div class="mono neg" style="font-size:17px;text-align:right;">-17.9% to -42.1% (MC_DQ)</div>
            </div>
          </div>
        </div>
        <div class="callout" style="margin-top:16px;">
          <strong>Open v10 Targets:</strong> Beat <code>HistGBDT</code> on Track 1A Daily Macro (+149.6R vs +76.1R), turn Track 1B FX Ticks positive with session/rollover awareness, and close the Agentic gap against Gemini (100 vs 70).
        </div>
      </div>
    </div>"""
    (OUT_DIR / "04_real_broker_margin_guard.html").write_text(_wrap(
        "Track 6 Symmetric Real Broker Margin Stress",
        "TRACK 6 · RAW ECN vs RETAIL MARGIN · HARD 50% STOP-OUT (DEAD=DEAD)",
        "Without Margin Guard, 6 of 7 AI Models Fail Retail Margin",
        "Replayed with empirical live broker spreads, 17:00 EST overnight swaps (Wed 3×), ESMA leverage, and permanent 50% stop-out — symmetrically tested on every model.",
        c4_body, "tag tag-red",
    ), encoding="utf-8")

    print(f"Generated 4 keynote-grade 1600x900 X/Twitter launch cards -> {OUT_DIR}")


if __name__ == "__main__":
    main()
