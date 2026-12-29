#!/usr/bin/env python3
"""Build ONE unified, zero-friction Social Media Launch Hub HTML page where all platforms
(Facebook, X/Twitter 6-post thread, LinkedIn, Instagram/YouTube Shorts, Hacker News, Reddit),
all 9 verified launch graphics (5 square 1200x1200 + 4 widescreen 1600x900), and the 1080p
Announcement Video live in ONE clean place with one-click Copy & Download buttons!"""
from __future__ import annotations

import html
import pathlib

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUT_DOC = ROOT / "docs" / "releases" / "social_launch_hub.html"
OUT_WEB = ROOT / "web" / "public" / "benchmarks" / "social-hub.html"

POSTS = [
    {
        "id": "facebook",
        "platform": "Facebook · Main Launch Post",
        "badge": "Attach Video OR All 5 Square 1200×1200 Carousel PNGs",
        "color": "#3B82F6",
        "assets": "talyon_tradebench_v1_announcement.mp4 + fb_01..fb_05 (1200×1200)",
        "copy": """We just open-sourced Talyon-TradeBench v1.0 — and we're showing the exact spots where our own trading AI wins AND where it still loses.

Almost every "AI trading result" you see online is a cherry-picked screenshot with fake spreads, zero overnight swaps, and zero margin-call protection.

So we built a completely open, peer-reviewed trading AI benchmark — modeled on SWE-bench and BIG-bench — tested across 984+ million real market ticks, live empirical broker Bid/Ask spreads, overnight swaps (including Wednesday 3× rollover), and permanent 50% hard stop-outs (DEAD = DEAD).

Before publishing, two independent AI reviewers audited every script and weight file across 3 rounds — rejecting Rounds 1 and 2 until every single flaw was fixed.

Highlights from the real data:
✅ Blind Trading Entries (120 unseen markets): Our tiny $0 local Talyon v9.2 model scored +14.62R (+13.51R even at 2× spreads, 14.7ms/item), beating all 6 Google Gemini models on blind quant entries — while frontier Gemini models swept English reasoning traps (100/100 vs. our 2M TradeLM at 70/100).
✅ The Golden Zone: Running a frontier cloud LLM 50,000 times/year costs $12–$98+ per trader — enough to wipe out a $100–$500 retail account in API fees alone. Talyon runs locally in pure Rust at 12 µs/bar ($0 API).
✅ 110.3M Synchronized Live Ticks (Nov 2026): On real post-cutoff Bid/Ask ticks across 21 global markets, our 22 KB standalone model was the only positive strategy on Core-8 (+23.15R 1× / +3.68R 2×) and All-21 (+4.44R) — while openly losing -18.71R on strictly unseen FX exotics & altcoins.
✅ Real Retail Margin Stress + Full Honesty: Without Margin Guard, 6 of 7 AI models hit Margin Calls on a $500 retail account. With symmetric Margin Guard ON, all 7 AI models passed with 0 Margin Calls (Google Gemini 4 Carbon led gross ROI before API fees; Talyon passed at $0 API). On 30-year Daily Macro, HistGBDT (+149.6R) still beats our 5.5K MLP (+76.1R) — our exact target for v10.

Everything — benchmark code, all model submissions, open weights (.safetensors, .gguf v3, .onnx), and peer-review logs — is 100% free & MIT open source:
🌐 Live Leaderboard: https://jordan-hall.github.io/talyon-tradebench/
💻 GitHub (submit your own model via PR): https://github.com/Jordan-Hall/talyon-tradebench
🤗 Hugging Face Open Weights & Benchmark: https://huggingface.co/talyon
📊 Talyon Benchmarks Portal: https://talyontrading.com/benchmarks

(Risk & AI Honesty Notice: Trading financial markets carries substantial risk of loss. Simulated, backtested, or out-of-sample benchmark results never guarantee future profit. Any AI model can fail during market regime shifts, flash crashes, or rollover liquidity gaps. Use strictly at your own risk and verify all code and weights independently.)""",
    },
    {
        "id": "x_post_1",
        "platform": "X / Twitter · Thread Post 1/6 (Hook + Video)",
        "badge": "Attach talyon_tradebench_v1_announcement.mp4 (or 01_tradebench_v1_hero.png)",
        "color": "#D9A441",
        "assets": "talyon_tradebench_v1_announcement.mp4 / 01_tradebench_v1_hero.png",
        "copy": """Introducing Talyon-TradeBench v1.0 — an open, peer-reviewed, zero-leakage benchmark for evaluating specialized trading AI models, classical ML baselines, and frontier LLMs.

Most AI trading benchmarks are cherry-picked screenshots. We built a SWE-bench-style suite across 6 tracks & 984M+ real ticks, ran it through 3 rounds of adversarial peer review, and published every track where our own model wins AND where it loses.

Live leaderboard: https://jordan-hall.github.io/talyon-tradebench/
GitHub: https://github.com/Jordan-Hall/talyon-tradebench
HF: https://huggingface.co/datasets/talyon/Talyon-TradeBench-v1.0

What the real data shows 🧵""",
    },
    {
        "id": "x_post_2",
        "platform": "X / Twitter · Thread Post 2/6 (Methodology)",
        "badge": "Text Only (or 01_tradebench_v1_hero.png)",
        "color": "#D9A441",
        "assets": "No attachment required",
        "copy": """Before releasing v1.0, two independent reviewers audited every line of code, statistical test, and open-weight binary across 3 rounds — rejecting Rounds 1 & 2 until every flaw was fixed:

• Strict open[i+1] execution + unclipped overnight gap-through-stop fills
• 100% weekend & calendar-day PnL conservation (assert err < 1e-5, 0 sign mismatches)
• Exact Bid/Ask fills + 17:00 EST swaps (Wed 3×) + hard 50% stop-out (DEAD = DEAD)
• Symmetric Margin Guard OFF vs ON tested identically on every model
• Zero speed/cost bonus in quality scores (0.0R = 0.0 pts)
• 28/28 SHA-256 manifest + canary-tagged packs + anti-crawler sealed keys""",
    },
    {
        "id": "x_post_3",
        "platform": "X / Twitter · Thread Post 3/6 (Quant vs Agentic + Golden Zone)",
        "badge": "Attach 02_quant_vs_agentic_golden_zone.png",
        "color": "#D9A441",
        "assets": "02_quant_vs_agentic_golden_zone.png (1600×900)",
        "copy": """Finding 1 — Quant Alpha vs. Agentic Reasoning Split (Track 3: 224 Shuffled Blind Items)

When we strip latency/cost bonuses and score Quant Trading (0.0R = 0 pts) separately from Agentic Reasoning:
• Quant #1: Talyon v9.2 (29.5 pts · +3.36R 200T total · +14.62R 1× / +13.51R 2× entries · $0 local · 14.7 ms/item) — the only positive model overall.
• Agentic #1: All 6 Google Gemini models tie at 100.0 vs. our 2M edge TradeLM at 70.0.

Small specialized models lead blind quant execution at $0; frontier LLMs sweep English reasoning traps.""",
    },
    {
        "id": "x_post_4",
        "platform": "X / Twitter · Thread Post 4/6 (110.3M Real Ticks)",
        "badge": "Attach 03_live_nov2026_all_tick.png",
        "color": "#D9A441",
        "assets": "03_live_nov2026_all_tick.png (1600×900)",
        "copy": """Finding 2 — 110.3M Synchronized Post-Cutoff Real Ticks (Track 2: Nov 1–13, 2026 · 21 Markets, 13 Unseen)

Exact Mid features + Bid/Ask fills, zero look-ahead spreads:
• Full continuous tape: Talyon Standalone Edge (22 KB, zero wrapper) is the only positive strategy on Core-8 (+23.15R 1× / +3.68R 2×, Sharpe +3.66) and All-21 (+4.44R, 995t, p <= 0.0065) — while openly losing -18.71R on strictly unseen FX exotics & altcoins.
• 63-item blind snapshot pack: Google Gemini Helium leads AI models (+2.32R 1× / +1.29R 2×), beating Talyon (-2.26R) & local Qwen3 4B (-4.65R).""",
    },
    {
        "id": "x_post_5",
        "platform": "X / Twitter · Thread Post 5/6 (Margin Guard + Where We Lose)",
        "badge": "Attach 04_real_broker_margin_guard.png",
        "color": "#D9A441",
        "assets": "04_real_broker_margin_guard.png (1600×900)",
        "copy": """Finding 3 — Real Retail Broker Stress & Hard 50% Stop-Outs (Track 6)

Replayed across empirical live broker spreads, 17:00 EST swaps (Wed 3×), ESMA leverage & permanent 50% stop-out (DEAD=DEAD):
• Margin Guard OFF: 6 of 7 AI models hit Margin Calls (MC_DQ) on $500 retail margin.
• Symmetric Margin Guard ON: All 7 AI models drop to 0 margin calls (PASS). Google Gemini 4 Carbon leads gross ROI (+8.1% / +7.5% / +3.8% on $5k); Talyon passes Modes A/B (+4.9% / +1.8%) at $0 API.

And on Track 1A Daily Macro, HistGBDT (+149.6R) still beats our 5.5K MLP (+76.1R). On Track 1B FX Ticks, every active model loses net 1× spread.""",
    },
    {
        "id": "x_post_6",
        "platform": "X / Twitter · Thread Post 6/6 (Open Source CTA + Disclaimer)",
        "badge": "Attach fb_05_margin_guard_and_honesty.png (optional)",
        "color": "#D9A441",
        "assets": "All live links + disclaimer",
        "copy": """Everything is MIT open source today — 116 benchmark files, all frozen model submissions (Talyon, 6 Google Gemini models, Qwen3 4B), open weights (.safetensors, .gguf v3, .onnx IR-9), and 5,000 training traces. Submit your own model via PR:

• Leaderboard: https://jordan-hall.github.io/talyon-tradebench/
• GitHub: https://github.com/Jordan-Hall/talyon-tradebench
• HF Weights: https://huggingface.co/talyon/Talyon-Open-Trading-Models
• HF Dataset: https://huggingface.co/datasets/talyon/Talyon-TradeBench-v1.0

Next: Nexus v10 (day-of-week + session/rollover features + 8-bar sequence encoder + hybrid tree/neural utility distillation) is training right now against this frozen v1.0 scoreboard.

Risk & AI Notice: Trading carries substantial risk of loss. Simulated or OOS benchmark results never guarantee future profit. AI can fail during regime shifts. Verify everything independently.""",
    },
    {
        "id": "linkedin",
        "platform": "LinkedIn · Research Release Post",
        "badge": "Attach 1080p Announcement Video OR 5-Slide Carousel PDF/PNGs",
        "color": "#0EA5E9",
        "assets": "talyon_tradebench_v1_announcement.mp4 or fb_01..fb_05",
        "copy": """We are open-sourcing Talyon-TradeBench v1.0 — a peer-reviewed, zero-leakage, SWE-bench-style evaluation suite for trading AI models, classical ML baselines, and frontier LLMs.

Most trading AI evaluations hide unrealistic execution assumptions. Before releasing v1.0, two independent AI reviewers audited our code, statistical tests, and open-weight exports across three adversarial rounds.

Key engineering controls:
1. Strict next-bar-open fills + unclipped overnight gap-through-stop slippage.
2. Exact 100% calendar-day PnL conservation across all windows and baselines (0 sign mismatches).
3. Empirical live broker spreads, exact Bid/Ask execution on 984M+ real ticks, 17:00 EST swaps (Wednesday 3×), ESMA leverage caps, and permanent 50% stop-out (DEAD = DEAD).
4. Symmetric Margin Guard OFF vs. ON evaluated identically on every model.
5. Full disclosure of every track where our own 22 KB edge model leads AND where it loses:
   • Leads Track 3 Blind Quant Entries (+14.62R 1× / +13.51R 2× at $0 API / 12 µs pure Rust) and Track 2 Core-8 continuous ticks (+23.15R).
   • Loses to HistGBDT on Track 1A Daily Macro (+149.6R vs +76.1R), loses on Track 1B FX Ticks (-120.3R), loses on Track 2 Unseen-13 exotics (-18.71R), trails all 6 Google Gemini models on Track 3 English traps (70 vs 100), and trails Gemini 4 Carbon on Track 6 gross ROI (+8.1% vs +4.9% before API fees).

All code, submissions, open weights (.safetensors, .gguf v3, .onnx IR-9), and peer-review transcripts are MIT open source:
• Leaderboard: https://jordan-hall.github.io/talyon-tradebench/
• GitHub: https://github.com/Jordan-Hall/talyon-tradebench
• Hugging Face: https://huggingface.co/datasets/talyon/Talyon-TradeBench-v1.0

Risk & AI Honesty Disclaimer: Trading financial instruments carries substantial risk of loss. Simulated, backtested, or out-of-sample benchmark metrics never guarantee future performance. AI systems can fail during regime shifts or liquidity shocks. Verify all code and weights independently.""",
    },
    {
        "id": "short_video_caption",
        "platform": "Instagram Reels / YouTube / TikTok · Video Caption",
        "badge": "Attach talyon_tradebench_v1_announcement.mp4",
        "color": "#10B981",
        "assets": "talyon_tradebench_v1_announcement.mp4 (1920×1080, 30fps, stereo VO + soundtrack)",
        "copy": """Most "AI trading benchmarks" are rigged screenshots — zero spread, zero overnight swaps, zero margin calls.

We open-sourced Talyon-TradeBench v1.0:
• 984M+ real market ticks (exact Bid/Ask)
• Overnight swaps (Wed 3×) + permanent 50% stop-out (DEAD=DEAD)
• 13+ models tested blind (Talyon 22 KB Pure-Rust Edge, 6 Google Gemini LLMs, Qwen3 4B, HistGBDT, Logistic & classical rules)
• Full honesty: we show every track where our own model wins AND where it still loses.

Free & MIT Open Source on GitHub + Hugging Face:
jordan-hall.github.io/talyon-tradebench
huggingface.co/talyon

Risk Notice: Trading carries substantial risk of loss. Simulated or OOS benchmark results never guarantee future profit. AI can fail during regime shifts. #AI #QuantFinance #OpenSource #MachineLearning #TradingAI #AlgorithmicTrading""",
    },
    {
        "id": "hn_reddit",
        "platform": "Hacker News (Show HN) / Reddit (r/algotrading · r/MachineLearning)",
        "badge": "Link to https://jordan-hall.github.io/talyon-tradebench/",
        "color": "#F59E0B",
        "assets": "Direct link + technical comment",
        "copy": """Show HN: Talyon-TradeBench v1.0 – Open, peer-reviewed, zero-leakage trading AI benchmark (984M+ real ticks, real broker stop-outs)

URL: https://jordan-hall.github.io/talyon-tradebench/

We built an open SWE-bench-style benchmark for evaluating specialized trading models, classical ML baselines (HistGBDT, Logistic), and frontier LLMs across 6 tracks — and intentionally kept every track where our own model loses.

Technical highlights:
- Strictly causal 16-feature pipeline (future-truncation diff = 0.00e+00), purged walk-forward horizons (`ts_exit < fold_cutoff`), next-bar-open execution with unclipped gap-through-stop fills, and exact 100% calendar-day PnL conservation (`assert err < 1e-5`).
- 873.7M 8-year FX Bid/Ask ticks (Track 1B) + 110.3M synchronized Nov 1–13, 2026 real ticks across 21 markets including 13 strictly unseen markets (Track 2).
- Real retail broker execution (Track 6): empirical spreads, 17:00 EST swaps (Wed 3×), ESMA leverage, permanent 50% stop-out (DEAD=DEAD), tested symmetrically with Margin Guard OFF vs ON.
- Canary-tagged blind packs + password-sealed answer keys (`keys/eval_keys_canary.zip`), 28/28 SHA-256 checksums, and bit-exact `.safetensors`, `.gguf` v3, and `.onnx` IR-9 open weights.

Honest takeaways: HistGBDT (+149.6R) beats our 5.5K MLP (+76.1R) on 30-yr Daily Macro; every active model loses net 1× spread on 8-yr FX H1 ticks; frontier Google Gemini models sweep English reasoning traps (100 vs 70) and Gemini 4 Carbon leads Track 6 gross ROI; our 22 KB standalone edge model leads Track 3 blind entries (+14.62R at $0 / 12 µs) and Track 2 Core-8 continuous ticks (+23.15R).

Repo & PR submissions: https://github.com/Jordan-Hall/talyon-tradebench
Hugging Face: https://huggingface.co/datasets/talyon/Talyon-TradeBench-v1.0

Disclaimer: Research benchmark only — trading carries substantial risk of loss and past/simulated results never guarantee future returns.""",
    },
]


def main() -> None:
    raise SystemExit("The scores written into these posts are from v1.0 and were withdrawn (see tradebench_v1_2_correction.json). "
                     "Rewrite the copy from the current reports before building it again.")
    cards_html = []
    for p in POSTS:
        escaped = html.escape(p["copy"])
        cards_html.append(f"""
        <section class="post-card" id="{p['id']}">
          <div class="post-head">
            <div>
              <div class="post-title pt-{p['id']}">{html.escape(p['platform'])}</div>
              <div class="post-sub">{html.escape(p['badge'])} · <span class="mono">{html.escape(p['assets'])}</span></div>
            </div>
            <button class="copy-btn" type="button" data-copy-target="copy_{p['id']}">Copy Post</button>
          </div>
          <pre class="post-body" id="copy_{p['id']}">{escaped}</pre>
        </section>""")

    fb_imgs = [
        ("fb_01_cover.png", "Slide 1 · Keynote Cover"),
        ("fb_02_quant_vs_llm.png", "Slide 2 · Blind Entries vs 6 LLMs"),
        ("fb_03_golden_zone.png", "Slide 3 · The Golden Zone"),
        ("fb_04_live_ticks.png", "Slide 4 · 110.3M Real Ticks"),
        ("fb_05_margin_guard_and_honesty.png", "Slide 5 · Margin Guard & Honesty"),
    ]
    x_imgs = [
        ("01_tradebench_v1_hero.png", "X Card 1 · 6-Track Hero"),
        ("02_quant_vs_agentic_golden_zone.png", "X Card 2 · Quant + Golden Zone"),
        ("03_live_nov2026_all_tick.png", "X Card 3 · 110.3M Real Ticks"),
        ("04_real_broker_margin_guard.png", "X Card 4 · Margin Guard OFF vs ON"),
    ]

    css_text = """
:root { --bg:#06090E; --card:#0D121C; --bdr:#1E2A3D; --txt:#F1F5F9; --mut:#94A3B8; --gold:#D9A441; --pos:#10B981; }
* { box-sizing:border-box; margin:0; padding:0; }
body { background:var(--bg); color:var(--txt); font-family:'Inter',-apple-system,Segoe UI,Roboto,sans-serif; line-height:1.55; padding:32px 24px 80px; }
.wrap { max-width:1240px; margin:0 auto; }
header { display:flex; flex-wrap:wrap; align-items:center; justify-content:space-between; gap:20px; border-bottom:1px solid var(--bdr); padding-bottom:24px; margin-bottom:32px; }
.hdr-actions { display:flex; gap:10px; flex-wrap:wrap; }
.gold { color:var(--gold); }
.pos { color:var(--pos); font-weight:700; }
h1 { font-size:34px; font-weight:800; letter-spacing:-0.03em; }
h2 { font-size:22px; font-weight:800; margin:38px 0 14px; letter-spacing:-0.02em; }
.lead { color:var(--mut); font-size:16px; margin-top:6px; max-width:780px; }
.mono { font-family:ui-monospace,'JetBrains Mono',Consolas,monospace; font-size:12.5px; }
.video-box { background:var(--card); border:1px solid var(--bdr); border-radius:20px; padding:24px; margin-bottom:32px; }
.video-head { display:flex; justify-content:space-between; align-items:center; flex-wrap:wrap; gap:10px; }
.video-title { font-size:20px; font-weight:800; }
.video-sub { font-size:13.5px; color:var(--mut); }
video { width:100%; max-height:620px; border-radius:14px; background:#000; display:block; margin-top:14px; border:1px solid #26354D; }
.btn { display:inline-flex; align-items:center; gap:8px; background:var(--gold); color:#06090E; font-weight:800; padding:10px 18px; border-radius:10px; text-decoration:none; font-size:14px; }
.btn-ghost { background:transparent; color:var(--txt); border:1px solid var(--bdr); }
.nav-pills { display:flex; flex-wrap:wrap; gap:8px; margin:18px 0 26px; }
.nav-pills a { color:#CBD5E1; background:#0F172A; border:1px solid var(--bdr); padding:7px 14px; border-radius:999px; text-decoration:none; font-size:13px; font-weight:700; }
.nav-pills a:hover { border-color:var(--gold); color:var(--gold); }
.gal { display:grid; grid-template-columns:repeat(auto-fill,minmax(220px,1fr)); gap:16px; margin-bottom:24px; }
.gal.wide-grid { grid-template-columns:repeat(auto-fill,minmax(280px,1fr)); }
.img-tile { display:block; background:var(--card); border:1px solid var(--bdr); border-radius:14px; overflow:hidden; text-decoration:none; color:var(--txt); transition:transform .15s, border-color .15s; }
.img-tile:hover { transform:translateY(-2px); border-color:var(--gold); }
.img-tile img { width:100%; display:block; aspect-ratio:1/1; object-fit:cover; }
.img-tile.wide img { aspect-ratio:16/9; }
.img-cap { padding:10px 12px; font-size:13px; font-weight:700; display:flex; justify-content:space-between; align-items:center; }
.img-cap span { color:var(--gold); font-family:monospace; font-size:12px; }
.post-card { background:var(--card); border:1px solid var(--bdr); border-radius:18px; padding:22px 24px; margin-bottom:18px; }
.post-head { display:flex; flex-wrap:wrap; justify-content:space-between; align-items:center; gap:12px; margin-bottom:14px; }
.post-title { font-size:18px; font-weight:800; color:var(--gold); }
.pt-facebook { color:#60A5FA; }
.pt-linkedin { color:#38BDF8; }
.pt-short_video_caption { color:#10B981; }
.pt-hn_reddit { color:#F59E0B; }
.post-sub { font-size:13px; color:var(--mut); margin-top:3px; }
.copy-btn { background:#162235; color:#F8FAFC; border:1px solid #334155; padding:8px 16px; border-radius:10px; font-weight:700; cursor:pointer; font-size:13.5px; }
.copy-btn:hover { border-color:var(--gold); color:var(--gold); }
.copy-btn.ok { background:rgba(16,185,129,0.2); border-color:var(--pos); color:var(--pos); }
.post-body { white-space:pre-wrap; word-wrap:break-word; font-family:inherit; font-size:14.5px; color:#E2E8F0; background:#080C14; border:1px solid #182234; border-radius:12px; padding:16px 18px; line-height:1.58; }
footer { margin-top:40px; border-top:1px solid var(--bdr); padding-top:18px; font-size:12.5px; color:#64748B; }
""".strip()

    js_text = """
document.addEventListener('click', function (ev) {
  const btn = ev.target.closest('.copy-btn');
  if (!btn) return;
  const targetId = btn.getAttribute('data-copy-target');
  const el = targetId ? document.getElementById(targetId) : null;
  if (!el) return;
  navigator.clipboard.writeText(el.innerText).then(function () {
    const orig = btn.innerText;
    btn.innerText = 'Copied ✓';
    btn.classList.add('ok');
    setTimeout(function () { btn.innerText = orig; btn.classList.remove('ok'); }, 1800);
  });
});
""".strip()

    def _build_html(asset_prefix: str, external_csp: bool) -> str:
        fb_gal = "".join(
            f'<a class="img-tile" href="{asset_prefix}cards/facebook_carousel/{fn}" download="{fn}" target="_blank">'
            f'<img src="{asset_prefix}cards/facebook_carousel/{fn}" alt="{lbl}" loading="lazy"/>'
            f'<div class="img-cap">{lbl} <span>↓ PNG</span></div></a>'
            for fn, lbl in fb_imgs
        )
        x_gal = "".join(
            f'<a class="img-tile wide" href="{asset_prefix}cards/{fn}" download="{fn}" target="_blank">'
            f'<img src="{asset_prefix}cards/{fn}" alt="{lbl}" loading="lazy"/>'
            f'<div class="img-cap">{lbl} <span>↓ PNG</span></div></a>'
            for fn, lbl in x_imgs
        )
        head_assets = (
            '<link rel="stylesheet" href="/benchmarks/social-hub.css"/>'
            if external_csp else f"<style>{css_text}</style>"
        )
        foot_script = (
            '<script src="/benchmarks/social-hub.js" defer></script>'
            if external_csp else f"<script>{js_text}</script>"
        )
        return f"""<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"/><meta name="viewport" content="width=device-width,initial-scale=1"/>
<title>Talyon-TradeBench v1.0 — All-in-One Social Launch Hub</title>
{head_assets}
</head>
<body><div class="wrap">
  <header>
    <div>
      <h1>Talyon-TradeBench v1.0 · <span class="gold">Social Launch Hub</span></h1>
      <div class="lead">Every social post (Facebook, X/Twitter 6-post thread, LinkedIn, Reels/Shorts, HN/Reddit), all 9 verified launch graphics, and the 1080p Announcement Video in one place.</div>
    </div>
    <div class="hdr-actions">
      <a class="btn" href="{asset_prefix}talyon_tradebench_v1_announcement.mp4" download="talyon_tradebench_v1_announcement.mp4">↓ Download 1080p Video (MP4)</a>
      <a class="btn btn-ghost" href="https://jordan-hall.github.io/talyon-tradebench/" target="_blank">Live Leaderboard ↗</a>
    </div>
  </header>

  <section class="video-box">
    <div class="video-head">
      <div>
        <div class="video-title">Official 1080p Keynote Announcement Video</div>
        <div class="video-sub">1920×1080 · 30fps H.264 (+faststart) · Studio Neural Voiceover + Ambient Soundtrack · Ready for X, Facebook, LinkedIn &amp; YouTube</div>
      </div>
      <span class="mono pos">talyon_tradebench_v1_announcement.mp4</span>
    </div>
    <video controls preload="metadata" poster="{asset_prefix}cards/01_tradebench_v1_hero.png">
      <source src="{asset_prefix}talyon_tradebench_v1_announcement.mp4" type="video/mp4"/>
    </video>
  </section>

  <div class="nav-pills">
    <a href="#facebook">Facebook</a>
    <a href="#x_post_1">X Thread (1–6)</a>
    <a href="#linkedin">LinkedIn</a>
    <a href="#short_video_caption">Reels / Shorts</a>
    <a href="#hn_reddit">HN / Reddit</a>
    <a href="#gallery">All 9 Graphics</a>
  </div>

  <div id="gallery">
    <h2>Facebook / Instagram / LinkedIn — 5 Square 1200×1200 Carousel PNGs (Click Any to Download)</h2>
    <div class="gal">{fb_gal}</div>
    <h2>X / Twitter — 4 Widescreen 1600×900 Thread PNGs (Click Any to Download)</h2>
    <div class="gal wide-grid">{x_gal}</div>
  </div>

  <h2>One-Click Copy-Paste Posts (All Platforms)</h2>
  {"".join(cards_html)}

  <footer>
    <strong>Mandatory Risk &amp; AI Honesty Notice:</strong> Trading financial markets carries substantial risk of loss. Simulated, backtested, or out-of-sample benchmark results never guarantee future trading profit. Any AI model can make mistakes or fail during regime shifts, flash crashes, or rollover liquidity gaps. Use strictly at your own risk and verify all code, weights, and metrics independently.
  </footer>
</div>
{foot_script}
</body></html>"""

    OUT_DOC.parent.mkdir(parents=True, exist_ok=True)
    OUT_WEB.parent.mkdir(parents=True, exist_ok=True)
    OUT_DOC.write_text(_build_html("social_cards/", external_csp=False).replace("social_cards/cards/", "social_cards/"), encoding="utf-8")
    (OUT_WEB.parent / "social-hub.css").write_text(css_text, encoding="utf-8")
    (OUT_WEB.parent / "social-hub.js").write_text(js_text, encoding="utf-8")
    OUT_WEB.write_text(_build_html("/benchmarks/", external_csp=True), encoding="utf-8")
    print(f"SOCIAL_HUB_OK (CSP-clean) -> {OUT_DOC} & {OUT_WEB}")


if __name__ == "__main__":
    main()
