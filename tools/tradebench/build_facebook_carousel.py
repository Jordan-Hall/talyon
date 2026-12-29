#!/usr/bin/env python3
"""Generate 5 keynote-grade 1200x1200 Square Social Carousel Cards (Facebook / LinkedIn / Instagram / X)
with OpenAI / Anthropic / Linear visual craft — big typography, bold SVG charts, zero cramped tables,
100% verified Talyon-TradeBench v1.0 numbers, flat Talyon mark, and mandatory risk disclaimer."""
from __future__ import annotations

import json
import math
import pathlib

ROOT = pathlib.Path(__file__).resolve().parents[2]
REL = ROOT / "docs" / "releases"
OUT_DIR = REL / "social_cards" / "facebook_carousel"

FLAT_LOGO_SM = (
    '<svg width="36" height="36" viewBox="0 0 100 100" xmlns="http://www.w3.org/2000/svg">'
    '<rect width="100" height="100" rx="22" fill="#0B0F14" stroke="#2D3A4F" stroke-width="4"/>'
    '<g transform="translate(20 20) scale(0.6)">'
    '<path fill="#E8ECF1" fill-rule="evenodd" d="M1 3L36 15.5V39C36 54 28.5 66 15 75C21.5 48 16.5 23 1 3ZM15 23C18 33 25 39 36 39V32Z"/>'
    '<path fill="#E8ECF1" fill-rule="evenodd" transform="matrix(-1 0 0 1 100 0)" d="M1 3L36 15.5V39C36 54 28.5 66 15 75C21.5 48 16.5 23 1 3ZM15 23C18 33 25 39 36 39V32Z"/>'
    '<path fill="#D9A441" d="M41 17.5L50 22.5L59 17.5V56C59 73 55.5 87 50 98C44.5 87 41 73 41 56Z"/>'
    '</g></svg>'
)

FLAT_LOGO_HERO = (
    '<svg width="88" height="88" viewBox="0 0 100 100" xmlns="http://www.w3.org/2000/svg">'
    '<rect width="100" height="100" rx="24" fill="#0B0F14" stroke="#D9A441" stroke-opacity="0.45" stroke-width="3"/>'
    '<g transform="translate(20 20) scale(0.6)">'
    '<path fill="#E8ECF1" fill-rule="evenodd" d="M1 3L36 15.5V39C36 54 28.5 66 15 75C21.5 48 16.5 23 1 3ZM15 23C18 33 25 39 36 39V32Z"/>'
    '<path fill="#E8ECF1" fill-rule="evenodd" transform="matrix(-1 0 0 1 100 0)" d="M1 3L36 15.5V39C36 54 28.5 66 15 75C21.5 48 16.5 23 1 3ZM15 23C18 33 25 39 36 39V32Z"/>'
    '<path fill="#D9A441" d="M41 17.5L50 22.5L59 17.5V56C59 73 55.5 87 50 98C44.5 87 41 73 41 56Z"/>'
    '</g></svg>'
)

CSS = """
* { box-sizing: border-box; margin: 0; padding: 0; }
body {
  width: 1200px; height: 1200px; overflow: hidden;
  background: #06090E; color: #F1F5F9;
  font-family: 'Inter', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif;
  -webkit-font-smoothing: antialiased;
}
.frame {
  width: 1200px; height: 1200px; padding: 56px 60px 42px;
  display: flex; flex-direction: column; justify-content: space-between;
  position: relative;
  background:
    radial-gradient(760px 520px at 18% 0%, rgba(217,164,65,0.13), transparent 65%),
    radial-gradient(720px 520px at 88% 12%, rgba(59,130,246,0.12), transparent 65%),
    radial-gradient(640px 420px at 50% 100%, rgba(16,185,129,0.08), transparent 65%),
    radial-gradient(rgba(148,163,184,0.10) 1px, transparent 1px),
    #06090E;
  background-size: 100% 100%, 100% 100%, 100% 100%, 28px 28px, 100% 100%;
}
.top { display: flex; align-items: center; justify-content: space-between; }
.brand { display: flex; align-items: center; gap: 14px; font-size: 20px; font-weight: 800; letter-spacing: -0.02em; color: #E2E8F0; }
.slide-num {
  font-family: ui-monospace, 'JetBrains Mono', monospace;
  font-size: 14px; font-weight: 700; color: #94A3B8;
  background: rgba(15,23,42,0.85); border: 1px solid #243247;
  padding: 6px 14px; border-radius: 999px;
}
.eyebrow {
  display: inline-flex; align-items: center; gap: 10px;
  font-family: ui-monospace, 'JetBrains Mono', monospace;
  font-size: 14px; font-weight: 700; letter-spacing: 0.05em; text-transform: uppercase;
  padding: 7px 16px; border-radius: 999px;
  color: #10B981; background: rgba(16,185,129,0.12); border: 1px solid rgba(16,185,129,0.35);
}
.eyebrow-gold { color: #D9A441; background: rgba(217,164,65,0.13); border-color: rgba(217,164,65,0.38); }
.eyebrow-red { color: #FB7185; background: rgba(244,63,94,0.13); border-color: rgba(244,63,94,0.38); }
h1 { font-size: 56px; font-weight: 800; letter-spacing: -0.035em; line-height: 1.06; margin-top: 20px; }
h2 { font-size: 46px; font-weight: 800; letter-spacing: -0.03em; line-height: 1.08; margin-top: 16px; }
.lead { font-size: 23px; color: #94A3B8; margin-top: 14px; line-height: 1.42; max-width: 1040px; }
.card {
  background: rgba(13, 18, 28, 0.90); border: 1px solid #1F2B3E; border-radius: 22px;
  padding: 30px 32px; box-shadow: 0 24px 60px rgba(0,0,0,0.45);
}
.stat-grid { display: grid; grid-template-columns: 1fr 1fr; gap: 20px; margin-top: 28px; }
.stat {
  background: rgba(13, 18, 28, 0.92); border: 1px solid #1F2B3E; border-radius: 20px;
  padding: 26px 28px;
}
.stat-k { font-family: ui-monospace, monospace; font-size: 13px; text-transform: uppercase; letter-spacing: 0.08em; color: #7F8FA6; }
.stat-v { font-family: ui-monospace, monospace; font-size: 44px; font-weight: 800; letter-spacing: -0.03em; margin: 8px 0 6px; }
.stat-s { font-size: 16px; color: #94A3B8; line-height: 1.38; }
.gold { color: #D9A441; }
.pos { color: #10B981; }
.neg { color: #FB7185; }
.blue { color: #60A5FA; }
.mono { font-family: ui-monospace, 'JetBrains Mono', monospace; font-variant-numeric: tabular-nums; }
.callout {
  padding: 20px 24px; border-radius: 16px;
  background: rgba(18, 25, 39, 0.95); border: 1px solid #26354D; border-left: 4px solid #D9A441;
  font-size: 17.5px; color: #CBD5E1; line-height: 1.45;
}
.callout strong { color: #F8FAFC; }
.foot {
  border-top: 1px solid #1B2536; padding-top: 16px;
  display: flex; justify-content: space-between; align-items: flex-end; gap: 24px;
}
.disc { font-size: 12px; color: #64748B; line-height: 1.38; max-width: 780px; }
.url { font-family: ui-monospace, monospace; font-size: 13px; color: #94A3B8; font-weight: 700; text-align: right; white-space: nowrap; }
"""


def _page(title: str, slide: str, body: str) -> str:
    return f"""<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8" /><title>{title}</title>
<style>{CSS}</style></head>
<body><div class="frame">
  <div class="top">
    <div class="brand">{FLAT_LOGO_SM}<span>Talyon-TradeBench v1.0</span></div>
    <div class="slide-num">{slide}</div>
  </div>
  {body}
  <div class="foot">
    <div class="disc"><strong>Risk &amp; AI Honesty Notice:</strong> Trading carries substantial risk of loss. Past, simulated, or OOS benchmark results never guarantee future profit. AI can fail during regime shifts. Use at your own risk &amp; verify all code/weights independently.</div>
    <div class="url">jordan-hall.github.io/talyon-tradebench<br/>huggingface.co/talyon</div>
  </div>
</div></body></html>"""


def main() -> None:
    raise SystemExit("The scores written into these posts are from v1.0 and were withdrawn (see tradebench_v1_2_correction.json). "
                     "Rewrite the copy from the current reports before building it again.")
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    gaunt = json.loads((REL / "tradebench_v1_gauntlet_report.json").read_text(encoding="utf-8"))
    live = json.loads((REL / "tradebench_v1_live_nov2026_report.json").read_text(encoding="utf-8"))

    # --- SLIDE 1: KEYNOTE COVER ---
    s1 = f"""
    <div style="margin: auto 0;">
      <div style="display:flex;align-items:center;gap:22px;margin-bottom:26px;">
        {FLAT_LOGO_HERO}
        <div>
          <div class="eyebrow">OPEN SOURCE · 3-ROUND PEER REVIEWED · 28/28 SHA-256</div>
          <div style="font-size:16px;color:#94A3B8;margin-top:8px;font-family:ui-monospace,monospace;">GitHub · Hugging Face · MIT License</div>
        </div>
      </div>
      <h1>Introducing<br/><span class="gold">Talyon-TradeBench v1.0</span></h1>
      <div class="lead">
        Most "AI trading benchmarks" are rigged screenshots. We built a SWE-bench-style, zero-leakage trading AI benchmark — and published <strong>every track where our own model wins AND where it loses.</strong>
      </div>
      <div class="stat-grid">
        <div class="stat">
          <div class="stat-k">Real Market Tick Data</div>
          <div class="stat-v gold">984M+</div>
          <div class="stat-s">873.7M 8-yr FX ticks + 110.3M synchronized Nov 2026 real ticks (exact Bid/Ask)</div>
        </div>
        <div class="stat">
          <div class="stat-k">Models Evaluated Blind</div>
          <div class="stat-v blue">13+</div>
          <div class="stat-s">Talyon Edge, 6 Google Gemini models, Qwen3 4B, HistGBDT, Logistic &amp; classical rules</div>
        </div>
        <div class="stat">
          <div class="stat-k">Real Broker Execution</div>
          <div class="stat-v pos">DEAD=DEAD</div>
          <div class="stat-s">Empirical spreads, 17:00 EST swaps (Wed 3×), ESMA leverage &amp; permanent 50% stop-out</div>
        </div>
        <div class="stat">
          <div class="stat-k">Causal Leakage Audit</div>
          <div class="stat-v pos">0.00e+00</div>
          <div class="stat-s">Unanimous Round-3 peer-review approval · Open .safetensors, .gguf v3 &amp; .onnx IR-9</div>
        </div>
      </div>
      <div style="margin-top:26px;text-align:right;font-family:ui-monospace,monospace;font-size:15px;color:#D9A441;font-weight:700;">
        Swipe for the real head-to-head results &rarr;
      </div>
    </div>
    """
    (OUT_DIR / "fb_01_cover.html").write_text(_page("Slide 1 Cover", "01 / 05", s1), encoding="utf-8")

    # --- SLIDE 2: TRACK 3 BLIND ENTRIES (BIG DIVERGING BAR CHART) ---
    rows_e = sorted(gaunt["leaderboard"], key=lambda r: r["entry_net_r_1x"], reverse=True)
    W, H = 1016, 480
    zero_x = 408
    scale = 34.0  # px per R
    bars = f'<line x1="{zero_x}" y1="12" x2="{zero_x}" y2="{H-24}" stroke="#334155" stroke-width="2"/>'
    bars += f'<text x="{zero_x}" y="{H-4}" fill="#64748B" font-size="13" font-family="monospace" text-anchor="middle">0.0R</text>'
    for i, r in enumerate(rows_e):
        y = 24 + i * 62
        v = r["entry_net_r_1x"]
        nm = r["model"].replace("Google ", "").split(" (")[0]
        is_tal = "Talyon" in nm
        bw = max(6.0, abs(v) * scale)
        bx = zero_x if v >= 0 else zero_x - bw
        col = "#D9A441" if is_tal else ("#10B981" if v >= 0 else "#F43F5E")
        lbl_x = (zero_x + bw + 12) if v >= 0 else (zero_x - bw - 12)
        anc = "start" if v >= 0 else "end"
        bars += (
            f'<text x="0" y="{y+26}" fill="{"#F8FAFC" if is_tal else "#CBD5E1"}" font-size="17" font-weight="{"800" if is_tal else "600"}">{nm}</text>'
            f'<rect x="{bx:.1f}" y="{y+6}" width="{bw:.1f}" height="30" rx="7" fill="{col}"/>'
            f'<text x="{lbl_x:.1f}" y="{y+27}" fill="{col}" font-size="16" font-family="monospace" font-weight="800" text-anchor="{anc}">{v:+.2f}R</text>'
        )
    s2 = f"""
    <div>
      <div class="eyebrow eyebrow-gold">TRACK 3 · 120 SHUFFLED BLIND ENTRIES · ZERO SPEED BONUS</div>
      <h2>Small Trading AI vs.<br/>6 Frontier Cloud LLMs</h2>
      <div class="lead">Every model got the exact same anonymized market snapshots (tickers &amp; dates stripped, answer key quarantined). Here is post-spread entry return:</div>
    </div>
    <div class="card">
      <div style="font-size:15px;color:#94A3B8;margin-bottom:14px;font-family:ui-monospace,monospace;">BLIND ENTRY NET R (1× SPREAD) · TALYON ALSO +13.51R AT 2× STRESSED SPREADS</div>
      <svg viewBox="0 0 {W} {H}" style="width:100%;height:auto;display:block">{bars}</svg>
    </div>
    <div class="callout">
      <strong>Both sides of the truth:</strong> Talyon v9.2 is the <strong>only positive model on 200-trade total R (+3.36R)</strong> at <strong>$0 &amp; 14.7ms/item</strong> — while all 6 Google Gemini models crush English risk/earnings reasoning traps (<strong>100/100</strong> vs. our 2M edge TradeLM at <strong>70/100</strong>).
    </div>
    """
    (OUT_DIR / "fb_02_quant_vs_llm.html").write_text(_page("Slide 2 Quant vs LLMs", "02 / 05", s2), encoding="utf-8")

    # --- SLIDE 3: BIG MOBILE-READABLE GOLDEN ZONE ---
    W3, H3, pl, pr, pt, pb = 1016, 540, 78, 36, 36, 66
    xm = lambda c: pl + ((math.log10(c) - math.log10(0.04)) / (math.log10(280) - math.log10(0.04))) * (W3 - pl - pr)
    ym = lambda q: H3 - pb - (q / 38.0) * (H3 - pt - pb)
    svg3 = (
        f'<defs><radialGradient id="gzg" cx="30%" cy="30%" r="75%"><stop offset="0%" stop-color="#10B981" stop-opacity="0.22"/><stop offset="100%" stop-color="#10B981" stop-opacity="0.03"/></radialGradient></defs>'
        f'<rect x="{xm(0.04):.1f}" y="{ym(36):.1f}" width="{xm(3.0)-xm(0.04):.1f}" height="{ym(16)-ym(36):.1f}" rx="16" fill="url(#gzg)" stroke="#10B981" stroke-opacity="0.55" stroke-width="2" stroke-dasharray="8 5"/>'
        f'<text x="{xm(0.04)+20:.1f}" y="{ym(36)+32:.1f}" fill="#10B981" font-size="15" font-family="monospace" font-weight="800">THE GOLDEN ZONE · LOW COST + QUANT ALPHA</text>'
    )
    for v in (0, 10, 20, 30):
        svg3 += f'<line x1="{pl}" y1="{ym(v):.1f}" x2="{W3-pr}" y2="{ym(v):.1f}" stroke="#1B2638" stroke-width="1.2"/><text x="{pl-14}" y="{ym(v)+6:.1f}" fill="#7F8FA6" font-size="15" font-family="monospace" text-anchor="end">{v}</text>'
    for c in (0.1, 1, 10, 100):
        svg3 += f'<line x1="{xm(c):.1f}" y1="{pt}" x2="{xm(c):.1f}" y2="{H3-pb}" stroke="#141E2D" stroke-width="1.2"/><text x="{xm(c):.1f}" y="{H3-pb+28:.1f}" fill="#7F8FA6" font-size="15" font-family="monospace" text-anchor="middle">${c}</text>'
    svg3 += f'<text x="{W3/2:.1f}" y="{H3-8}" fill="#94A3B8" font-size="16" font-weight="600" text-anchor="middle">Est. Cost per 50,000 Live Bar Scans (USD · Log Scale)</text>'
    svg3 += f'<text x="22" y="{H3/2:.1f}" fill="#94A3B8" font-size="16" font-weight="600" text-anchor="middle" transform="rotate(-90 22 {H3/2:.1f})">Quant Trading Score (0.0R = 0 pts)</text>'

    # Unified Talyon orb
    tx, ty = xm(0.10), ym(29.5)
    svg3 += (
        f'<circle cx="{tx:.1f}" cy="{ty:.1f}" r="26" fill="#D9A441" fill-opacity="0.22"/>'
        f'<circle cx="{tx:.1f}" cy="{ty:.1f}" r="14" fill="#D9A441" stroke="#06090E" stroke-width="3"/>'
        f'<text x="{tx+24:.1f}" y="{ty-4:.1f}" fill="#F8FAFC" font-size="18" font-weight="800">Talyon v9.2 (Unified)</text>'
        f'<text x="{tx+24:.1f}" y="{ty+18:.1f}" fill="#D9A441" font-size="14" font-family="monospace" font-weight="700">$0 local / ~$0.10 hosted · 14.7ms</text>'
        f'<text x="{tx+24:.1f}" y="{ty+38:.1f}" fill="#10B981" font-size="14" font-family="monospace" font-weight="800">Quant Score 29.5 (#1 Overall)</text>'
    )
    for lbl, c, q, col, lx, ly in [
        ("Gemini Helium ($11.75 · Quant 3.2)", 11.75, 3.2, "#10B981", 545, 248),
        ("Gemini 4 Hydrogen ($11.75 · Quant 0.0)", 11.75, 0.0, "#3B82F6", 545, 288),
        ("Orchestrator Neon & Carbon ($15 · Quant 0.0)", 15.0, 0.0, "#A855F7", 545, 328),
        ("Gemini 4 Carbon & Neon ($97.50 · Quant 0.0)", 97.5, 0.0, "#FB7185", 545, 368),
    ]:
        cx, cy = xm(c), ym(q)
        svg3 += (
            f'<line x1="{cx:.1f}" y1="{cy:.1f}" x2="{lx-10:.1f}" y2="{ly-5:.1f}" stroke="{col}" stroke-opacity="0.5" stroke-width="1.5" stroke-dasharray="4 4"/>'
            f'<circle cx="{cx:.1f}" cy="{cy:.1f}" r="9" fill="{col}" stroke="#06090E" stroke-width="2.5"/>'
            f'<text x="{lx:.1f}" y="{ly:.1f}" fill="{col}" font-size="15" font-family="monospace" font-weight="700">{lbl}</text>'
        )
    s3 = f"""
    <div>
      <div class="eyebrow">COST vs. QUANT QUALITY · ONE UNIFIED TALYON ENTRY</div>
      <h2>Why Cloud LLM APIs<br/>Can Wipe Out Small Accounts</h2>
      <div class="lead">Scanning live markets 50,000 times/year costs $12&ndash;$98+ on frontier cloud APIs — wiping out $100&ndash;$500 retail accounts before a single trade even fills.</div>
    </div>
    <div class="card">
      <svg viewBox="0 0 {W3} {H3}" style="width:100%;height:auto;display:block">{svg3}</svg>
    </div>
    <div class="callout">
      <strong>Pure-Rust Edge Economics:</strong> Talyon runs locally in <strong>12 &mu;s/bar</strong> (82,900 bars/sec on 1 CPU core, 0 GPU needed) at <strong>$0</strong> — or ~$0.10 per 1M decisions if cloud-hosted on commodity CPUs.
    </div>
    """
    (OUT_DIR / "fb_03_golden_zone.html").write_text(_page("Slide 3 Golden Zone", "03 / 05", s3), encoding="utf-8")

    # --- SLIDE 4: TRACK 2 LIVE 110.3M REAL TICKS ---
    c8 = live["full_tape_sequential"]["core_8"]["strategies"]
    t2_items = [
        ("Talyon Standalone (22 KB)", c8["Talyon_Standalone_Edge"]["net_r_1x"], "#10B981", "+3.68R even at 2× spreads"),
        ("Always SELL", c8["Always_SELL"]["net_r_1x"], "#64748B", "Naive short baseline"),
        ("Classical EMA-20 Trend", c8["EMA20_Trend"]["net_r_1x"], "#F59E0B", "Trend-following baseline"),
        ("Classical RSI-14 MeanRev", c8["RSI14_MeanRev"]["net_r_1x"], "#FB7185", "Mean-reversion baseline"),
        ("Always BUY (Buy & Hold)", c8["Always_BUY_BuyAndHold"]["net_r_1x"], "#F43F5E", "Passive long baseline"),
    ]
    W4, H4 = 1016, 410
    z4 = 815
    sc4 = 2.45  # px per R
    svg4 = f'<line x1="{z4}" y1="10" x2="{z4}" y2="{H4-22}" stroke="#334155" stroke-width="2"/>'
    svg4 += f'<text x="{z4}" y="{H4-4}" fill="#64748B" font-size="13" font-family="monospace" text-anchor="middle">0.0R</text>'
    for i, (nm, val, col, sub) in enumerate(t2_items):
        y = 22 + i * 74
        bw = min(390.0, max(10.0, abs(val) * sc4))
        bx = z4 if val >= 0 else z4 - bw
        lx = (z4 + bw + 14) if val >= 0 else (z4 - bw - 14)
        anc = "start" if val >= 0 else "end"
        svg4 += (
            f'<text x="0" y="{y+24}" fill="#F1F5F9" font-size="17.5" font-weight="700">{nm}</text>'
            f'<text x="0" y="{y+44}" fill="#7F8FA6" font-size="13">{sub}</text>'
            f'<rect x="{bx:.1f}" y="{y+12}" width="{bw:.1f}" height="32" rx="8" fill="{col}"/>'
            f'<text x="{lx:.1f}" y="{y+34}" fill="{col}" font-size="16.5" font-family="monospace" font-weight="800" text-anchor="{anc}">{val:+.2f}R</text>'
        )
    s4 = f"""
    <div>
      <div class="eyebrow">TRACK 2 · 110,349,315 SYNCHRONIZED POST-CUTOFF TICKS</div>
      <h2>Tested on Real Nov 2026<br/>Bid/Ask Market Ticks</h2>
      <div class="lead">21 global markets (FX, gold, oil, indices, crypto) over the exact same UTC window (Nov 1&ndash;13, 2026) — zero look-ahead spreads, exact Bid/Ask fills.</div>
    </div>
    <div class="card">
      <div style="font-size:15px;color:#94A3B8;margin-bottom:14px;font-family:ui-monospace,monospace;">CORE-8 FULL CONTINUOUS TAPE · NET 1× R (484 TRADES · SHARPE +3.66 · ALL-21: +4.44R)</div>
      <svg viewBox="0 0 {W4} {H4}" style="width:100%;height:auto;display:block">{svg4}</svg>
    </div>
    <div class="callout" style="border-left-color:#FB7185;">
      <strong>Full Honesty Disclosure:</strong> On the <strong>13 strictly unseen</strong> FX exotics &amp; altcoins, Talyon Standalone still lost <strong>&minus;18.71R</strong> (though beating Buy&amp;Hold &minus;435R &amp; EMA-20 &minus;278R, p=0.0000). On the 63-item snapshot pack, <strong>Google Gemini Helium (+2.32R)</strong> beat Talyon (&minus;2.26R) &amp; Qwen3 4B (&minus;4.65R).
    </div>
    """
    (OUT_DIR / "fb_04_live_ticks.html").write_text(_page("Slide 4 Real Ticks", "04 / 05", s4), encoding="utf-8")

    # --- SLIDE 5: MARGIN GUARD OFF vs ON + WHERE WE LOSE + CTA ---
    s5 = f"""
    <div>
      <div class="eyebrow eyebrow-red">TRACK 6 · REAL RETAIL BROKER EXECUTION &amp; HARD 50% STOP-OUT</div>
      <h2>Margin Guard OFF vs. ON<br/>&amp; Where We Still Lose</h2>
      <div class="lead">Replayed with empirical live broker spreads, 17:00 EST overnight swaps (Wed 3×), ESMA leverage, and permanent 50% stop-out (DEAD = DEAD).</div>
    </div>
    <div style="display:grid;grid-template-columns:1fr 1fr;gap:22px;">
      <div class="card" style="border-color:rgba(244,63,94,0.45);background:linear-gradient(180deg, rgba(244,63,94,0.10), rgba(13,18,28,0.94));">
        <div class="stat-k neg">Margin Guard OFF ($500 Retail)</div>
        <div class="stat-v neg">6 / 7 FAIL</div>
        <div style="font-size:17px;color:#E2E8F0;line-height:1.5;margin-top:8px;">
          Without pre-trade margin protection, <strong>Talyon, Gemini Neon, Helium, Carbon, Hydrogen &amp; Orch Neon</strong> all hit Margin Calls (<code>MC_DQ</code>). Always BUY hit 6 MCs (&minus;17.9% to &minus;42.1%).
        </div>
      </div>
      <div class="card" style="border-color:rgba(16,185,129,0.45);background:linear-gradient(180deg, rgba(16,185,129,0.10), rgba(13,185,28,0.03), rgba(13,18,28,0.94));">
        <div class="stat-k pos">Symmetric Margin Guard ON</div>
        <div class="stat-v pos">7 / 7 PASS</div>
        <div style="font-size:17px;color:#E2E8F0;line-height:1.5;margin-top:8px;">
          With identical Margin Guard rules applied symmetrically to every model, <strong>all 7 AI models drop to 0 Margin Calls</strong>. <strong>Gemini 4 Carbon</strong> leads gross ROI (+8.1% / +7.5% / +3.8% on $5k); Talyon passes at $0 API.
        </div>
      </div>
    </div>
    <div class="card" style="padding:24px 28px;">
      <div style="font-size:16px;font-weight:800;color:#D9A441;margin-bottom:10px;letter-spacing:0.03em;text-transform:uppercase;font-family:ui-monospace,monospace;">Where Talyon v9.2 Still Loses (Our v10 Targets)</div>
      <div style="display:grid;grid-template-columns:1fr 1fr;gap:14px;font-size:16.5px;color:#CBD5E1;line-height:1.45;">
        <div>&bull; <strong>Track 1A Daily Macro:</strong> <code>HistGBDT</code> (+149.6R) beats our 5.5K MLP (+76.1R)</div>
        <div>&bull; <strong>Track 1B FX Ticks H1:</strong> All active models negative net 1× spread (&minus;120R)</div>
        <div>&bull; <strong>Track 3 English Traps:</strong> 6 Gemini LLMs score 100 vs. TradeLM 70</div>
        <div>&bull; <strong>All Open Source Today:</strong> Weights, submissions, code &amp; peer reviews</div>
      </div>
    </div>
    """
    (OUT_DIR / "fb_05_margin_guard_and_honesty.html").write_text(_page("Slide 5 Margin & Honesty", "05 / 05", s5), encoding="utf-8")

    print(f"Generated 5 square 1200x1200 keynote carousel cards -> {OUT_DIR}")


if __name__ == "__main__":
    main()
