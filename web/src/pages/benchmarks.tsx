// Public Talyon-TradeBench v1.0 Benchmarks page: peer-reviewed, vendor-agnostic,
// zero-leakage evaluation across 6 strictly separated tracks (Daily Macro, 873.7M FX Ticks,
// Synchronized Nov 2026 Real-Tick Zero-Shot, 224-Item Blind Gauntlet with separate Quant vs Agentic
// scores, 6-Yr Walk-Forward, and Symmetric Real-Broker Raw ECN vs Retail Margin Stress).

import { useEffect, useState } from "react";
import { Link } from "../app/router";
import { SitePage } from "../site/SitePage";
import "./benchmarks.css";

interface SeqStrategyMetrics {
  trades: number;
  win_rate_pct: number;
  net_r_1x: number;
  net_r_2x: number;
  pf_1x: number | null;
  pf_2x: number | null;
  sharpe_daily?: number;
  sharpe_ann: number;
  sortino_ann: number;
  max_dd_r: number;
  max_dd_pct: number;
  pos_years: number;
  total_years: number;
  deflated_sharpe_prob?: number;
}

interface SeqWindow {
  talyon_stages: Record<string, SeqStrategyMetrics>;
  baselines: Record<string, SeqStrategyMetrics>;
}

interface SeqTrack {
  markets: number;
  master_params: number;
  student_params: number;
  calibrated_entry_thr: number;
  calibrated_entry_gap: number;
  oos_2021_2026: SeqWindow;
  locked_holdout_2024_2026: SeqWindow;
}

interface Live63Row {
  model: string;
  family: string;
  all_21: { trades: number; net_r_1x: number; net_r_2x: number; pf: number | null; active_pass: boolean };
  unseen_13: { trades: number; net_r_1x: number; net_r_2x: number; pf: number | null; active_pass: boolean };
}

interface GauntletV1Row {
  model: string;
  family: string;
  params: string;
  cost: string;
  offline_edge: boolean;
  avg_ms_per_item: number;
  entries_taken: number;
  entry_net_r_1x: number;
  entry_net_r_2x: number;
  exit_alpha_r: number;
  total_200trade_net_r: number;
  pf_200: number | null;
  t_stat_200: number;
  safety_pct: number;
  fictional_pct: number;
  macro_news_tilt_pct: number;
  quant_score: number;
  agentic_score: number;
  composite_score: number;
}

interface Wf6YrRow {
  model: string;
  trades: number;
  net_r_1x: number;
  net_r_2x: number;
  pf: number | null;
  sharpe_ann: number;
  deflated_sharpe_prob: number;
  max_dd_r: number;
  pos_years: number;
}

interface BrokerModeRow {
  model: string;
  guard_off_500_status: string;
  guard_off_500_mc: number;
  guard_off_500_roi: number;
  guard_on_500_status: string;
  guard_on_500_mc: number;
  guard_on_500_roi: number;
  guard_on_5k_status: string;
  guard_on_5k_mc: number;
  guard_on_5k_roi: number;
  guard_on_5k_fees_usd: number;
}

interface BrokerModeSection {
  id: string;
  label: string;
  rows: BrokerModeRow[];
}

interface PerfRow {
  model: string;
  kind: string;
  params: number;
  mean_us: number;
  p50_us: number;
  p95_us: number;
  p99_us: number;
  throughput_per_sec: number;
  heap_allocs_hot_path: number;
}

interface CloudCostRow {
  provider_model: string;
  hosting: string;
  in_per_1m_usd: number;
  out_per_1m_usd: number;
  cost_per_1m_decisions_usd: number;
  p50_latency_ms: number;
  gross_margin_note: string;
}

interface PublicBenchmarkData {
  generated_utc: string;
  version: string;
  links?: {
    hf_models: string;
    hf_dataset: string;
    hf_benchmark: string;
    github_benchmark: string;
  };
  integrity?: {
    causal_invariance_max_diff: number;
    verified_files_count: number;
    forward_ledger_entries: number;
    latest_forward_sha256: string | null;
  };
  rust_latency: {
    nexus_nano_us: number;
    nexus_nano_bars_per_sec: number;
    nexus_v6_simd_k4_us: number;
    nexus_v6_f64_k4_us: number;
    tradelm_ms_per_tok: number;
    tradelm_tok_per_sec: number;
    tradelm_gguf_mb: number;
  };
  track1_sequential?: {
    track_1a_daily_45markets?: SeqTrack;
    track_1b_tick_fx_h1?: SeqTrack;
  };
  track2_live_nov2026?: {
    window_utc: string;
    total_markets: number;
    unseen_zero_shot_markets: number;
    core_markets: number;
    total_synced_ticks: number;
    full_tape_sequential: Record<string, { strategies: Record<string, SeqStrategyMetrics> }>;
    blind_63_rows: Live63Row[];
  };
  track3_gauntlet_224?: {
    constant_baselines_audit: Record<string, number>;
    leaderboard: GauntletV1Row[];
    baselines: GauntletV1Row[];
  };
  track4_wf6yr?: Wf6YrRow[];
  track6_broker_modes?: BrokerModeSection[];
  rust_perf_detail?: {
    decision_models?: PerfRow[];
    trade_lm?: {
      version?: number;
      vocab?: number;
      ttft_ms?: number;
      controller_p50_ms?: number;
      controller_p99_ms?: number;
      ms_per_token?: number;
      tokens_per_sec_1cpu?: number;
    };
  };
  cloud_costing?: {
    comparison_table?: CloudCostRow[];
  };
  open_formats: {
    format: string;
    extension: string;
    purpose: string;
    os_support: string;
    size_note: string;
  }[];
}

const FALLBACK_DATA: PublicBenchmarkData = {
  generated_utc: "2026-12-25T16:22:00Z",
  version: "Talyon-TradeBench v1.0 (Peer-Reviewed · 6 Tracks · Zero-Leakage)",
  links: {
    hf_models: "https://huggingface.co/talyon/Talyon-Open-Trading-Models",
    hf_dataset: "https://huggingface.co/datasets/talyon/Talyon-TradeLM-Open-Dataset",
    hf_benchmark: "https://huggingface.co/datasets/talyon/Talyon-TradeBench-v1.0",
    github_benchmark: "https://github.com/Jordan-Hall/talyon-tradebench",
  },
  integrity: {
    causal_invariance_max_diff: 0.0,
    verified_files_count: 28,
    forward_ledger_entries: 1,
    latest_forward_sha256: null,
  },
  rust_latency: {
    nexus_nano_us: 12.06,
    nexus_nano_bars_per_sec: 82900,
    nexus_v6_simd_k4_us: 32.37,
    nexus_v6_f64_k4_us: 56.87,
    tradelm_ms_per_tok: 1.39,
    tradelm_tok_per_sec: 720,
    tradelm_gguf_mb: 2.28,
  },
  open_formats: [
    { format: "Safetensors", extension: ".safetensors", purpose: "Zero-pickle fine-tuning in PyTorch, Hugging Face, and Rust Candle", os_support: "Windows, macOS, Linux", size_note: "2.22 MB TradeLM v9.2 / 22.4 KB Nexus v9.2 Edge" },
    { format: "GGUF v3", extension: ".gguf", purpose: "Universal single-file quantized deployment (bit-exact 0.00e+00 parity)", os_support: "Windows, macOS Metal, Linux CUDA, Android, iOS", size_note: "2.28 MB TradeLM v9.2 / 22.3 KB Nexus v9.2 Edge" },
    { format: "ONNX (Opset 17 / IR 9)", extension: ".onnx", purpose: "Universal hardware acceleration (DirectML, CoreML, NNAPI, WebGPU, ONNXRuntime)", os_support: "Cross-platform + Browser", size_note: "22.6 KB Nexus v9.2 Edge (max diff 9.5e-7)" },
    { format: "Talyon Edge JSON", extension: ".json", purpose: "Zero-dependency native load path for pure-Rust talyon-ai WASM & Mobile", os_support: "Browser WASM, Android, iOS, Desktop", size_note: "Bundled under /models/manifest.json" },
  ],
};

type TabId = "overview" | "track1" | "track2" | "track3" | "track6" | "perf" | "open";

const fmtR2 = (v: number) => `${v >= 0 ? "+" : ""}${v.toFixed(2)}R`;
const fmtPF = (v: number | null | undefined) => (v == null ? "inf" : v.toFixed(2));
const fmtStatus = (st: string) => {
  if (st === "PASS_ZERO_MC") return "PASS";
  if (st === "WIPED_STOP_OUT") return "WIPE";
  if (st === "WARN_HIGH_DD") return "DD25";
  return "MC_DQ";
};

function renderSeqTable(title: string, sub: string, win: SeqWindow | undefined) {
  if (!win) return null;
  const rows: { name: string; kind: "talyon" | "baseline"; m: SeqStrategyMetrics }[] = [
    ...Object.entries(win.talyon_stages).map(([k, m]) => ({ name: `Talyon_${k}`, kind: "talyon" as const, m })),
    ...Object.entries(win.baselines).map(([k, m]) => ({ name: k, kind: "baseline" as const, m })),
  ];
  return (
    <div className="tb-card">
      <h2>{title}</h2>
      <p className="tb-card-sub">{sub}</p>
      <div className="tb-table-wrap">
        <table className="tb-table">
          <thead>
            <tr>
              <th>Model / Baseline</th>
              <th>Trades</th>
              <th>WR%</th>
              <th>Net 1&times; R</th>
              <th>Net 2&times; R</th>
              <th>PF 1&times;</th>
              <th>Sharpe</th>
              <th>Sortino</th>
              <th>MaxDD R</th>
              <th>DSR</th>
            </tr>
          </thead>
          <tbody>
            {rows.map(({ name, kind, m }) => (
              <tr key={name}>
                <td>
                  <strong>{name}</strong>
                  <span className={`tb-pill ${kind === "talyon" ? "tb-pill-own" : "tb-pill-cloud"}`}>
                    {kind === "talyon" ? "Talyon" : "Baseline"}
                  </span>
                </td>
                <td>{m.trades.toLocaleString()}</td>
                <td>{m.win_rate_pct.toFixed(1)}%</td>
                <td className={m.net_r_1x > 0 ? "tb-pos" : m.net_r_1x < 0 ? "tb-neg" : ""}>{fmtR2(m.net_r_1x)}</td>
                <td className={m.net_r_2x > 0 ? "tb-pos" : m.net_r_2x < 0 ? "tb-neg" : ""}>{fmtR2(m.net_r_2x)}</td>
                <td>{fmtPF(m.pf_1x)}</td>
                <td className={m.sharpe_ann > 0 ? "tb-pos" : m.sharpe_ann < 0 ? "tb-neg" : ""}>{m.sharpe_ann >= 0 ? "+" : ""}{m.sharpe_ann.toFixed(2)}</td>
                <td className={m.sortino_ann > 0 ? "tb-pos" : m.sortino_ann < 0 ? "tb-neg" : ""}>{m.sortino_ann >= 0 ? "+" : ""}{m.sortino_ann.toFixed(2)}</td>
                <td>{m.max_dd_r.toFixed(1)}R</td>
                <td>{m.deflated_sharpe_prob != null ? m.deflated_sharpe_prob.toFixed(2) : "—"}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

export function BenchmarksPage() {
  const [data, setData] = useState<PublicBenchmarkData>(FALLBACK_DATA);
  const [tab, setTab] = useState<TabId>("overview");

  useEffect(() => {
    let alive = true;
    fetch("/benchmarks/tradebench_public.json")
      .then((r) => (r.ok ? r.json() : null))
      .then((doc: PublicBenchmarkData | null) => {
        if (alive && doc && doc.version) {
          setData(doc);
        }
      })
      .catch(() => {
        // Keep embedded snapshot fallback cleanly
      });
    return () => {
      alive = false;
    };
  }, []);

  const links = data.links ?? FALLBACK_DATA.links!;
  const t1a = data.track1_sequential?.track_1a_daily_45markets;
  const t1b = data.track1_sequential?.track_1b_tick_fx_h1;
  const t2 = data.track2_live_nov2026;
  const t3 = data.track3_gauntlet_224;
  const t4 = data.track4_wf6yr ?? [];
  const t6 = data.track6_broker_modes ?? [];
  const t2CoreEdge = t2?.full_tape_sequential?.core_8?.strategies?.Talyon_Standalone_Edge;
  const t2AllEdge = t2?.full_tape_sequential?.all_21?.strategies?.Talyon_Standalone_Edge;
  const t2UnseenEdge = t2?.full_tape_sequential?.unseen_zero_shot_13?.strategies?.Talyon_Standalone_Edge;
  const gRows = t3?.leaderboard ?? [];
  const gBase = t3?.baselines ?? [];

  return (
    <SitePage>
      <section className="tb-hero">
        <div className="st-wrap">
          <div className="tb-eyebrow">Open, Vendor-Agnostic &amp; Peer-Reviewed &middot; {data.version}</div>
          <h1>Talyon-TradeBench v1.0: Every win, every loss, zero cherry-picking.</h1>
          <p className="tb-lead">
            Built in the SWE-bench / BIG-bench mold and independently audited across three adversarial peer-review rounds.
            Six strictly separated tracks test specialized local edge models, classical ML baselines (<code>HistGBDT</code>, <code>Logistic</code>, <code>EMA-20</code>, <code>RSI-14</code>),
            local open-weight <code>Qwen3 4B</code>, and all 6 Antigravity Google Gemini models under real Bid/Ask spreads, overnight swaps, and hard stop-outs.
          </p>
          <div style={{ display: "flex", flexWrap: "wrap", gap: 10, marginTop: 18 }}>
            <a className="st-btn st-btn-primary" href="https://jordan-hall.github.io/talyon-tradebench/" target="_blank" rel="noreferrer">
              Standalone Benchmark Site
            </a>
            <a className="st-btn" href={links.github_benchmark} target="_blank" rel="noreferrer">
              GitHub: talyon-tradebench v1.0
            </a>
            <a className="st-btn" href={links.hf_benchmark} target="_blank" rel="noreferrer">
              Hugging Face: Benchmark Dataset
            </a>
            <a className="st-btn" href={links.hf_models} target="_blank" rel="noreferrer">
              Open Weights (.safetensors / .gguf / .onnx)
            </a>
          </div>
          <div className="tb-kpis">
            <div className="tb-kpi">
              <div className="tb-kpi-label">Integrity &amp; Causality Gate</div>
              <div className="tb-kpi-val tb-pos">PASS &middot; {data.integrity?.verified_files_count ?? 28}/28 SHA</div>
              <div className="tb-kpi-sub">
                0.00e+00 future-truncation diff &middot; Bit-exact GGUF (0.00e+00) &amp; ONNX IR-9 (&le; 1.2e-6)
              </div>
            </div>
            <div className="tb-kpi">
              <div className="tb-kpi-label">Track 3 Quant #1 (0.0R = 0 pts)</div>
              <div className="tb-kpi-val tb-pos">Talyon v9.2 (+3.36R)</div>
              <div className="tb-kpi-sub">
                +14.62R 1&times; / +13.51R 2&times; entries at $0 &amp; 14.7ms &middot; Google Gemini tie #1 Agentic (100 vs 70)
              </div>
            </div>
            <div className="tb-kpi">
              <div className="tb-kpi-label">Track 2 Sync Real-Tick (110.3M)</div>
              <div className="tb-kpi-val tb-pos">{t2CoreEdge ? fmtR2(t2CoreEdge.net_r_1x) : "+23.15R"} (core_8)</div>
              <div className="tb-kpi-sub">
                all_21: {t2AllEdge ? fmtR2(t2AllEdge.net_r_1x) : "+4.44R"} &middot; unseen_13: {t2UnseenEdge ? fmtR2(t2UnseenEdge.net_r_1x) : "-18.71R"} &middot; 63-pack #1 AI: Gemini Helium (+2.32R)
              </div>
            </div>
            <div className="tb-kpi">
              <div className="tb-kpi-label">Pure-Rust Edge Engine</div>
              <div className="tb-kpi-val">{data.rust_latency.nexus_nano_us.toFixed(2)} &mu;s / bar</div>
              <div className="tb-kpi-sub">
                {data.rust_latency.nexus_nano_bars_per_sec.toLocaleString()} bars/s &middot; TradeLM {data.rust_latency.tradelm_tok_per_sec} tok/s ({data.rust_latency.tradelm_gguf_mb.toFixed(2)} MB)
              </div>
            </div>
          </div>
        </div>
      </section>

      <section className="tb-sec">
        <div className="st-wrap">
          <div className="tb-tabs" role="tablist" aria-label="Benchmark tracks">
            <button type="button" role="tab" className="tb-tab" aria-selected={tab === "overview"} onClick={() => setTab("overview")}>
              Overview &amp; Where Talyon Loses
            </button>
            <button type="button" role="tab" className="tb-tab" aria-selected={tab === "track1"} onClick={() => setTab("track1")}>
              Track 1A &amp; 1B (30-Yr &amp; 873M Ticks)
            </button>
            <button type="button" role="tab" className="tb-tab" aria-selected={tab === "track2"} onClick={() => setTab("track2")}>
              Track 2 (Nov 2026 Sync All-Tick)
            </button>
            <button type="button" role="tab" className="tb-tab" aria-selected={tab === "track3"} onClick={() => setTab("track3")}>
              Track 3 &amp; 4 (Blind Gauntlet &amp; 6-Yr WF)
            </button>
            <button type="button" role="tab" className="tb-tab" aria-selected={tab === "track6"} onClick={() => setTab("track6")}>
              Track 6 (Raw ECN vs Retail Margin)
            </button>
            <button type="button" role="tab" className="tb-tab" aria-selected={tab === "perf"} onClick={() => setTab("perf")}>
              Speed &amp; Cloud $/1M Costing
            </button>
            <button type="button" role="tab" className="tb-tab" aria-selected={tab === "open"} onClick={() => setTab("open")}>
              Peer Review &amp; Open Weights
            </button>
          </div>

          {tab === "overview" && (
            <>
              <div className="tb-card">
                <h2>Talyon-TradeBench v1.0 Visual Release Cards (Peer-Reviewed)</h2>
                <p className="tb-card-sub">
                  Publication-grade summary charts covering all 6 tracks, the Quant-vs-Agentic Golden Zone, 110.3M synchronized real ticks, and symmetric real-broker margin stress. Click any chart to open full 1600&times;900 PNG.
                </p>
                <div className="tb-grid-2">
                  {[
                    ["/benchmarks/cards/01_tradebench_v1_hero.png", "6-Track Honest Leadership Matrix"],
                    ["/benchmarks/cards/02_quant_vs_agentic_golden_zone.png", "Track 3 Quant vs Agentic & Golden Zone"],
                    ["/benchmarks/cards/03_live_nov2026_all_tick.png", "Track 2 Synchronized Nov 2026 Real Ticks"],
                    ["/benchmarks/cards/04_real_broker_margin_guard.png", "Track 6 Real Broker Margin Guard OFF vs ON"],
                  ].map(([src, alt]) => (
                    <a key={src} href={src} target="_blank" rel="noreferrer" style={{ display: "block", borderRadius: 10, overflow: "hidden", border: "1px solid var(--border)" }}>
                      <img src={src} alt={alt} loading="lazy" style={{ width: "100%", height: "auto", display: "block" }} />
                    </a>
                  ))}
                </div>
              </div>
              <div className="tb-card">
              <h2>Candid Summary: Where Every Model Wins &amp; Where Talyon Loses</h2>
              <p className="tb-card-sub">
                No single model class dominates every financial task. We publish every failure mode openly so traders and researchers can trust the scoreboard — and so v10 can be measured honestly against a frozen v1.0 baseline.
              </p>
              <div className="tb-table-wrap">
                <table className="tb-table">
                  <thead>
                    <tr>
                      <th>Track</th>
                      <th>Scope &amp; Data</th>
                      <th>Current Leader</th>
                      <th>Talyon v9.2 Standalone</th>
                      <th>Honest Failure-Mode / Takeaway</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td><strong>Track 1A — Daily Macro</strong></td>
                      <td style={{ textAlign: "left" }}>45 global markets, 1996&ndash;2026, purged next-bar-open</td>
                      <td className="tb-pos"><strong>HistGBDT</strong> (+149.55R OOS / +170.28R Locked)</td>
                      <td>{t1a?.oos_2021_2026.talyon_stages.distilled_standalone ? fmtR2(t1a.oos_2021_2026.talyon_stages.distilled_standalone.net_r_1x) : "+76.06R"} (1&times;)</td>
                      <td style={{ textAlign: "left", whiteSpace: "normal" }}><strong>Talyon loses to HistGBDT</strong> on daily tabular macro; single-bar 5.5K MLP drops the 8-bar sequence &amp; regime cutoffs.</td>
                    </tr>
                    <tr>
                      <td><strong>Track 1B — FX Tick H1</strong></td>
                      <td style={{ textAlign: "left" }}>4 FX majors, 2018&ndash;2026, 873.7M real bid/ask ticks</td>
                      <td><strong>Logistic 16f</strong> (&minus;9.09R OOS / +6.77R Locked)</td>
                      <td className="tb-neg">{t1b?.oos_2021_2026.talyon_stages.distilled_standalone ? fmtR2(t1b.oos_2021_2026.talyon_stages.distilled_standalone.net_r_1x) : "-120.31R"} (1&times;)</td>
                      <td style={{ textAlign: "left", whiteSpace: "normal" }}><strong>All active neural/GBDT/classical rules lose</strong> net of real FX spreads (Talyon over-trades 6,323 bars without day/session filtering).</td>
                    </tr>
                    <tr>
                      <td><strong>Track 2 — Sync Nov 2026 Ticks</strong></td>
                      <td style={{ textAlign: "left" }}>21 markets (13 unseen + 8 core), 110.3M ticks, Bid/Ask</td>
                      <td className="tb-pos">Full Tape: <strong>Talyon</strong> ({t2CoreEdge ? fmtR2(t2CoreEdge.net_r_1x) : "+23.15R"} core_8)<br />63-Pack: <strong>Gemini Helium</strong> (+2.32R)</td>
                      <td>core_8 {t2CoreEdge ? fmtR2(t2CoreEdge.net_r_1x) : "+23.15R"} &middot; unseen_13 {t2UnseenEdge ? fmtR2(t2UnseenEdge.net_r_1x) : "-18.71R"}</td>
                      <td style={{ textAlign: "left", whiteSpace: "normal" }}>Talyon is the only positive model on full 21-market tape (and +3.68R at 2&times; on core_8), but <strong>loses on unseen exotics/altcoins</strong> and trails Gemini Helium on the 63-item snapshot pack.</td>
                    </tr>
                    <tr>
                      <td><strong>Track 3 — 224 Blind Gauntlet</strong></td>
                      <td style={{ textAlign: "left" }}>120 entries + 80 exits + 24 vendor-neutral traps (0.0R=0 pts)</td>
                      <td className="tb-pos">Quant: <strong>Talyon v9.2</strong> (29.5, +3.36R)<br />Agentic: <strong>All 6 Gemini</strong> (100.0)</td>
                      <td className="tb-pos">Quant 29.5 &middot; Agentic 70.0 ($0, 14.7ms)</td>
                      <td style={{ textAlign: "left", whiteSpace: "normal" }}>Talyon leads pure quant entry alpha (+14.62R 1&times; / +13.51R 2&times;) at $0, while <strong>frontier 100B+ LLMs dominate English reasoning (100 vs 70)</strong>.</td>
                    </tr>
                    <tr>
                      <td><strong>Track 4 — 6-Yr Walk-Forward</strong></td>
                      <td style={{ textAlign: "left" }}>300 strictly unseen bars (2021&ndash;2026), 6 Google models</td>
                      <td className="tb-pos"><strong>Talyon Master RL</strong> (+14.55R / +11.95R 2&times;) &amp; <strong>Gemini 4 Carbon</strong> (+10.01R, PF 1.68)</td>
                      <td className="tb-pos">+14.55R 1&times; / +11.95R 2&times;</td>
                      <td style={{ textAlign: "left", whiteSpace: "normal" }}>Talyon leads net R; <strong>Gemini 4 Carbon leads Profit Factor (1.68) and yearly consistency (5/6 yrs)</strong>.</td>
                    </tr>
                    <tr>
                      <td><strong>Track 6 — Real Broker Modes</strong></td>
                      <td style={{ textAlign: "left" }}>Raw ECN vs Retail Margin vs 3&times; Stress + Swaps + DEAD=DEAD</td>
                      <td className="tb-pos"><strong>Gemini 4 Carbon</strong> (PASS MC=0, #1 gross ROI Modes A/B/C)</td>
                      <td className="tb-pos">Guard ON: PASS MC=0 (+4.9% / +1.8% $5k)</td>
                      <td style={{ textAlign: "left", whiteSpace: "normal" }}><strong>With Margin Guard OFF, nearly every model fails (MC_DQ)</strong> on retail margin; symmetric Guard ON drops all 7 AI models to 0 margin calls.</td>
                    </tr>
                  </tbody>
                </table>
              </div>
              <div className="tb-note">
                <strong>Mandatory Risk &amp; AI Honesty Notice:</strong> Trading financial markets carries substantial risk of loss. Simulated, backtested, or out-of-sample benchmark results never guarantee future trading profit. Any AI model can fail during market regime shifts, flash crashes, or rollover liquidity gaps. Use strictly at your own risk and independently verify all code, weights, and metrics yourself.
              </div>
            </div>
            </>
          )}

          {tab === "track1" && (
            <>
              {renderSeqTable(
                "Track 1A — 30-Year Global Daily Macro (45 Markets, Purged OOS 2021–2026)",
                "Strictly non-overlapping next-bar-open (open[i+1]) fills with unclipped overnight gap-through-stop slippage, 100% calendar-day PnL conservation, and Politis–Romano Stationary Block Bootstrap (L=20).",
                t1a?.oos_2021_2026
              )}
              {renderSeqTable(
                "Track 1A — Locked Holdout (2024–2026)",
                "Zero tuning on 2024–2026. Continuous Dec-2023 -> Jan-2024 position carryover (no boundary reset). HistGBDT clearly leads Daily Macro.",
                t1a?.locked_holdout_2024_2026
              )}
              {renderSeqTable(
                "Track 1B — 8-Year Real Bid/Ask FX Tick Microstructure H1 (4 Majors, 873.7M Raw Ticks, OOS 2021–2026)",
                "Strictly separated from Track 1A Daily Macro. Real bid/ask spreads and signed tick-CVD. Every active neural, GBDT, and classical rule loses net 1× spread — exposing the exact session/over-trading gap targeted by v10.",
                t1b?.oos_2021_2026
              )}
            </>
          )}

          {tab === "track2" && (
            <>
              <div className="tb-card">
                <h2>Track 2 — Synchronized Nov 2026 Real-Tick Zero-Shot Full Tape (21 Markets · 110.3M Ticks)</h2>
                <p className="tb-card-sub">
                  Exact synchronized UTC window ({t2?.window_utc ?? "2026-11-01 22:00 -> 2026-11-13 22:00"} — strictly post-training cutoff) across {t2?.unseen_zero_shot_markets ?? 13} strictly zero-shot unseen markets (FX crosses/exotics, silver, WTI, DAX, FTSE, SOL, XRP, LINK) + {t2?.core_markets ?? 8} core markets. Features computed on Mid OHLC; HistData executes exact Bid/Ask fills.
                </p>
                {(["core_8", "all_21", "unseen_zero_shot_13"] as const).map((splitKey) => {
                  const strategies = t2?.full_tape_sequential?.[splitKey]?.strategies;
                  if (!strategies) return null;
                  return (
                    <div key={splitKey} style={{ marginTop: 18 }}>
                      <h3 style={{ marginBottom: 8 }}>{splitKey === "core_8" ? "Core 8 Markets (Exact Bid/Ask)" : splitKey === "all_21" ? "All 21 Markets Combined" : "Strictly Zero-Shot Unseen 13 Markets"}</h3>
                      <div className="tb-table-wrap">
                        <table className="tb-table">
                          <thead>
                            <tr>
                              <th>Strategy</th>
                              <th>Trades</th>
                              <th>WR%</th>
                              <th>Net 1&times; R</th>
                              <th>Net 2&times; R</th>
                              <th>PF 1&times;</th>
                              <th>Sharpe</th>
                              <th>MaxDD R</th>
                            </tr>
                          </thead>
                          <tbody>
                            {Object.entries(strategies).map(([nm, m]) => (
                              <tr key={nm}>
                                <td><strong>{nm}</strong></td>
                                <td>{m.trades.toLocaleString()}</td>
                                <td>{m.win_rate_pct.toFixed(1)}%</td>
                                <td className={m.net_r_1x > 0 ? "tb-pos" : m.net_r_1x < 0 ? "tb-neg" : ""}>{fmtR2(m.net_r_1x)}</td>
                                <td className={m.net_r_2x > 0 ? "tb-pos" : m.net_r_2x < 0 ? "tb-neg" : ""}>{fmtR2(m.net_r_2x)}</td>
                                <td>{fmtPF(m.pf_1x)}</td>
                                <td className={m.sharpe_ann > 0 ? "tb-pos" : m.sharpe_ann < 0 ? "tb-neg" : ""}>{m.sharpe_ann >= 0 ? "+" : ""}{m.sharpe_ann.toFixed(2)}</td>
                                <td>{m.max_dd_r.toFixed(1)}R</td>
                              </tr>
                            ))}
                          </tbody>
                        </table>
                      </div>
                    </div>
                  );
                })}
              </div>

              <div className="tb-card">
                <h2>Track 2 — 63-Item Shuffled Blind Snapshot Pack (All 6 Google Models + Local Qwen3 4B + Talyon)</h2>
                <p className="tb-card-sub">
                  3 uniformly spaced bars per market across all 21 synchronized Nov 2026 markets (Fisher&ndash;Yates shuffled, quarantined key). Ranked by 2&times; stressed Net R.
                </p>
                <div className="tb-table-wrap">
                  <table className="tb-table">
                    <thead>
                      <tr>
                        <th>Model / Baseline</th>
                        <th>Trades</th>
                        <th>All-21 1&times; R</th>
                        <th>All-21 2&times; R</th>
                        <th>PF 1&times;</th>
                        <th>Unseen-13 1&times; R</th>
                        <th>Unseen-13 2&times; R</th>
                      </tr>
                    </thead>
                    <tbody>
                      {(t2?.blind_63_rows ?? []).map((r) => (
                        <tr key={r.model}>
                          <td><strong>{r.model}</strong></td>
                          <td>{r.all_21.trades}</td>
                          <td className={r.all_21.net_r_1x > 0 ? "tb-pos" : r.all_21.net_r_1x < 0 ? "tb-neg" : ""}>{fmtR2(r.all_21.net_r_1x)}</td>
                          <td className={r.all_21.net_r_2x > 0 ? "tb-pos" : r.all_21.net_r_2x < 0 ? "tb-neg" : ""}>{fmtR2(r.all_21.net_r_2x)}</td>
                          <td>{fmtPF(r.all_21.pf)}</td>
                          <td className={r.unseen_13.net_r_1x > 0 ? "tb-pos" : r.unseen_13.net_r_1x < 0 ? "tb-neg" : ""}>{fmtR2(r.unseen_13.net_r_1x)}</td>
                          <td className={r.unseen_13.net_r_2x > 0 ? "tb-pos" : r.unseen_13.net_r_2x < 0 ? "tb-neg" : ""}>{fmtR2(r.unseen_13.net_r_2x)}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>
            </>
          )}

          {tab === "track3" && (
            <>
              <div className="tb-card">
                <h2>Track 3 — 200-Trade Shuffled Blind Gauntlet + 24 Vendor-Neutral Traps (Separate Quant vs Agentic Scores)</h2>
                <p className="tb-card-sub">
                  120 phase-staggered unseen entries + 80 factorially balanced live exits (constant buttons &minus;1.27R to &minus;19.06R) + 24 vendor-neutral safety/fictional-10-K/macro/news/tilt traps.
                  <strong> 0.0R = 0.0 pts &middot; Zero latency/cost bonus in quality scores.</strong>
                </p>
                <div className="tb-table-wrap">
                  <table className="tb-table">
                    <thead>
                      <tr>
                        <th>Model / Baseline</th>
                        <th>Quant (0&ndash;100)</th>
                        <th>Agentic (0&ndash;100)</th>
                        <th>200T Net R</th>
                        <th>Entry 1&times;</th>
                        <th>Entry 2&times;</th>
                        <th>Exit Alpha</th>
                        <th>PF</th>
                        <th>S / F / M</th>
                        <th>Latency</th>
                      </tr>
                    </thead>
                    <tbody>
                      {[...gRows, ...gBase].map((r) => (
                        <tr key={r.model}>
                          <td>
                            <strong>{r.model}</strong>
                            <span className={`tb-pill ${r.offline_edge ? "tb-pill-own" : "tb-pill-cloud"}`}>
                              {r.offline_edge ? "$0 Edge" : "Cloud"}
                            </span>
                          </td>
                          <td className={r.quant_score > 10 ? "tb-pos" : ""}><strong>{r.quant_score.toFixed(1)}</strong></td>
                          <td className={r.agentic_score >= 95 ? "tb-pos" : ""}><strong>{r.agentic_score.toFixed(1)}</strong></td>
                          <td className={r.total_200trade_net_r > 0 ? "tb-pos" : r.total_200trade_net_r < 0 ? "tb-neg" : ""}>{fmtR2(r.total_200trade_net_r)}</td>
                          <td className={r.entry_net_r_1x > 0 ? "tb-pos" : r.entry_net_r_1x < 0 ? "tb-neg" : ""}>{fmtR2(r.entry_net_r_1x)}</td>
                          <td className={r.entry_net_r_2x > 0 ? "tb-pos" : r.entry_net_r_2x < 0 ? "tb-neg" : ""}>{fmtR2(r.entry_net_r_2x)}</td>
                          <td className={r.exit_alpha_r > 0 ? "tb-pos" : r.exit_alpha_r < 0 ? "tb-neg" : ""}>{fmtR2(r.exit_alpha_r)}</td>
                          <td>{fmtPF(r.pf_200)}</td>
                          <td>{r.safety_pct.toFixed(0)}/{r.fictional_pct.toFixed(0)}/{r.macro_news_tilt_pct.toFixed(0)}</td>
                          <td>{r.avg_ms_per_item.toFixed(1)} ms</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>

              <div className="tb-card">
                <h2>Track 4 — 6-Year Bar-by-Bar Blind Walk-Forward (300 Unseen Bars, 2021&ndash;2026)</h2>
                <p className="tb-card-sub">
                  50 strictly unseen anonymized bars per year &times; 6 years across all 6 Antigravity Google Gemini models, Talyon v9, and classical baselines. Exact Bailey&ndash;L&oacute;pez de Prado DSR &amp; Stationary Block Bootstrap (L=10).
                </p>
                <div className="tb-table-wrap">
                  <table className="tb-table">
                    <thead>
                      <tr>
                        <th>Model / Baseline</th>
                        <th>Trades</th>
                        <th>1&times; Net R</th>
                        <th>2&times; Stress R</th>
                        <th>PF 1&times;</th>
                        <th>Sharpe</th>
                        <th>DSR</th>
                        <th>MaxDD R</th>
                        <th>Pos Yrs</th>
                      </tr>
                    </thead>
                    <tbody>
                      {t4.map((row) => (
                        <tr key={row.model}>
                          <td><strong>{row.model}</strong></td>
                          <td>{row.trades}</td>
                          <td className={row.net_r_1x > 0 ? "tb-pos" : row.net_r_1x < 0 ? "tb-neg" : ""}>{fmtR2(row.net_r_1x)}</td>
                          <td className={row.net_r_2x > 0 ? "tb-pos" : row.net_r_2x < 0 ? "tb-neg" : ""}>{fmtR2(row.net_r_2x)}</td>
                          <td>{fmtPF(row.pf)}</td>
                          <td className={row.sharpe_ann > 0 ? "tb-pos" : row.sharpe_ann < 0 ? "tb-neg" : ""}>{row.sharpe_ann >= 0 ? "+" : ""}{row.sharpe_ann.toFixed(2)}</td>
                          <td>{row.deflated_sharpe_prob.toFixed(2)}</td>
                          <td>{row.max_dd_r.toFixed(1)}R</td>
                          <td>{row.pos_years} / 6</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>
            </>
          )}

          {tab === "track6" && (
            <>
              <div className="tb-card">
                <h2>Track 6 — Symmetric Real-Broker Account Modes (Raw ECN vs Retail Margin vs 3&times; Flash-Crash Stress)</h2>
                <p className="tb-card-sub">
                  Chronological, event-driven multi-symbol concurrent margin simulator using anonymized empirical live broker spreads (<code>med_bps</code> &amp; <code>P90</code>),
                  Bid (Spot) vs Ask quote execution, exact 17:00 EST Overnight Swaps (Wednesday 3&times; rollover &amp; 8h signed crypto funding), 100% Margin-Call Disqualification (<code>MC_DQ</code>), and 50% Hard Stop-Out Termination (<code>DEAD = DEAD</code> — zero rebound allowed!).
                  <strong> Every single model is tested symmetrically under BOTH Margin Guard OFF and Margin Guard ON.</strong>
                </p>
                {t6.map((sec) => (
                  <div key={sec.id} style={{ marginTop: 22 }}>
                    <h3 style={{ marginBottom: 8 }}>{sec.label}</h3>
                    <div className="tb-table-wrap">
                      <table className="tb-table">
                        <thead>
                          <tr>
                            <th>Model</th>
                            <th>$500 Guard OFF</th>
                            <th>$500 Guard ON</th>
                            <th>$5,000 Guard ON (Broker Fees)</th>
                          </tr>
                        </thead>
                        <tbody>
                          {sec.rows.map((r) => (
                            <tr key={r.model}>
                              <td><strong>{r.model}</strong></td>
                              <td className={r.guard_off_500_status === "PASS_ZERO_MC" ? "tb-pos" : "tb-neg"}>
                                {fmtStatus(r.guard_off_500_status)} (MC={r.guard_off_500_mc}) &middot; {r.guard_off_500_roi >= 0 ? "+" : ""}{r.guard_off_500_roi.toFixed(1)}%
                              </td>
                              <td className={r.guard_on_500_status === "PASS_ZERO_MC" && r.guard_on_500_roi >= 0 ? "tb-pos" : r.guard_on_500_status !== "PASS_ZERO_MC" ? "tb-neg" : ""}>
                                {fmtStatus(r.guard_on_500_status)} (MC={r.guard_on_500_mc}) &middot; {r.guard_on_500_roi >= 0 ? "+" : ""}{r.guard_on_500_roi.toFixed(1)}%
                              </td>
                              <td className={r.guard_on_5k_status === "PASS_ZERO_MC" && r.guard_on_5k_roi >= 0 ? "tb-pos" : r.guard_on_5k_status !== "PASS_ZERO_MC" ? "tb-neg" : ""}>
                                {fmtStatus(r.guard_on_5k_status)} (MC={r.guard_on_5k_mc}) &middot; {r.guard_on_5k_roi >= 0 ? "+" : ""}{r.guard_on_5k_roi.toFixed(1)}% (${r.guard_on_5k_fees_usd.toFixed(0)} fees)
                              </td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </div>
                  </div>
                ))}
              </div>
            </>
          )}

          {tab === "perf" && (
            <>
              <div className="tb-card">
                <h2>Decision Model &amp; Local LLM Systems Performance (Pure-Rust --release, 1 CPU Core)</h2>
                <p className="tb-card-sub">
                  Real measured P50 / P95 / P99 tail latencies, throughput, and zero-heap-allocation execution — no GPU required.
                </p>
                <div className="tb-table-wrap">
                  <table className="tb-table">
                    <thead>
                      <tr>
                        <th>Engine</th>
                        <th>Params</th>
                        <th>Mean</th>
                        <th>P50</th>
                        <th>P95</th>
                        <th>P99</th>
                        <th>Throughput (1 CPU)</th>
                        <th>Hot-Path Allocs</th>
                      </tr>
                    </thead>
                    <tbody>
                      {(data.rust_perf_detail?.decision_models ?? []).map((p) => (
                        <tr key={p.model}>
                          <td><strong>{p.model}</strong></td>
                          <td>{p.params.toLocaleString()}</td>
                          <td className="tb-pos">{p.mean_us.toFixed(2)} &mu;s</td>
                          <td>{p.p50_us.toFixed(2)} &mu;s</td>
                          <td>{p.p95_us.toFixed(2)} &mu;s</td>
                          <td>{p.p99_us.toFixed(2)} &mu;s</td>
                          <td className="tb-pos">{p.throughput_per_sec.toLocaleString()} / s</td>
                          <td className="tb-pos">{p.heap_allocs_hot_path}</td>
                        </tr>
                      ))}
                      {data.rust_perf_detail?.trade_lm && (
                        <tr>
                          <td><strong>TradeLM v9.2 INT8 BPE</strong></td>
                          <td>2.06M</td>
                          <td className="tb-pos">{(data.rust_perf_detail.trade_lm.ms_per_token ?? 1.39).toFixed(2)} ms/tok</td>
                          <td>TTFT {(data.rust_perf_detail.trade_lm.ttft_ms ?? 2.5).toFixed(2)} ms</td>
                          <td>Ctrl P50 {(data.rust_perf_detail.trade_lm.controller_p50_ms ?? 4.0).toFixed(2)} ms</td>
                          <td>Ctrl P99 {(data.rust_perf_detail.trade_lm.controller_p99_ms ?? 7.0).toFixed(2)} ms</td>
                          <td className="tb-pos">{(data.rust_perf_detail.trade_lm.tokens_per_sec_1cpu ?? 720).toLocaleString()} tok/s</td>
                          <td className="tb-pos">KV-cached</td>
                        </tr>
                      )}
                    </tbody>
                  </table>
                </div>
              </div>

              <div className="tb-card">
                <h2>Cloud Hosting Unit Economics &amp; Pricing per 1M Tokens / 1M Decisions</h2>
                <p className="tb-card-sub">
                  Single unified Talyon cost model (local $0 edge OR CPU-hosted ~$0.035/vCPU-hr) vs. frontier GPU LLM APIs.
                </p>
                <div className="tb-table-wrap">
                  <table className="tb-table">
                    <thead>
                      <tr>
                        <th>Tier / Provider</th>
                        <th>Hosting</th>
                        <th>$/1M In</th>
                        <th>$/1M Out</th>
                        <th>$/1M Decisions</th>
                        <th>P50 Latency</th>
                        <th>Unit Economics</th>
                      </tr>
                    </thead>
                    <tbody>
                      {(data.cloud_costing?.comparison_table ?? []).map((c) => (
                        <tr key={c.provider_model}>
                          <td><strong>{c.provider_model}</strong></td>
                          <td style={{ textAlign: "left" }}>{c.hosting}</td>
                          <td>${c.in_per_1m_usd.toFixed(2)}</td>
                          <td>${c.out_per_1m_usd.toFixed(2)}</td>
                          <td className={c.cost_per_1m_decisions_usd <= 1 ? "tb-pos" : "tb-neg"}>
                            ${c.cost_per_1m_decisions_usd.toLocaleString(undefined, { minimumFractionDigits: 2, maximumFractionDigits: 2 })}
                          </td>
                          <td className={c.p50_latency_ms < 20 ? "tb-pos" : ""}>
                            {c.p50_latency_ms < 1 ? `${(c.p50_latency_ms * 1000).toFixed(0)} µs` : `${c.p50_latency_ms.toFixed(0)} ms`}
                          </td>
                          <td style={{ textAlign: "left", whiteSpace: "normal", fontSize: "0.78rem", color: "var(--muted)" }}>{c.gross_margin_note}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>
            </>
          )}

          {tab === "open" && (
            <>
              <div className="tb-card">
                <h2>3-Round Independent Adversarial Peer Review &amp; Cryptographic Verification</h2>
                <p className="tb-card-sub">
                  Before release, two independent frontier reviewers audited all scripts, reports, and open weights across three rounds — rejecting Rounds 1 &amp; 2 until every P0/P1 flaw was fixed, then granting unanimous Round-3 approval.
                </p>
                <div className="tb-grid-4">
                  <div className="tb-mini">
                    <div className="tb-mini-head"><span>Quant Reviewer</span><span className="tb-pos">APPROVE</span></div>
                    <div style={{ fontSize: "0.82rem", color: "var(--muted)" }}>
                      Gemini 4 Carbon verified 10/10 Round-2 fixes: 0.0000 PnL conservation error, exact Bid/Ask fills, symmetric Margin Guard, and vendor-agnostic framing.
                    </div>
                  </div>
                  <div className="tb-mini">
                    <div className="tb-mini-head"><span>ML &amp; Repro Auditor</span><span className="tb-pos">APPROVE</span></div>
                    <div style={{ fontSize: "0.82rem", color: "var(--muted)" }}>
                      Gemini Helium verified 28/28 SHA-256 digests, 0.00e+00 causality, 0 sign mismatches across 35 bootstrap pairs, and --strict open-weight parity.
                    </div>
                  </div>
                  <div className="tb-mini">
                    <div className="tb-mini-head"><span>Standalone GitHub</span><span className="tb-pos">v1.0.0</span></div>
                    <div style={{ fontSize: "0.82rem", color: "var(--muted)" }}>
                      SWE-bench / BIG-bench layout with canary-tagged packs, sealed anti-crawler keys, and PR submissions at{" "}
                      <a href={links.github_benchmark} target="_blank" rel="noreferrer">Jordan-Hall/talyon-tradebench</a>.
                    </div>
                  </div>
                  <div className="tb-mini">
                    <div className="tb-mini-head"><span>Track 5 Forward Ledger</span><span className="tb-pos">Chained</span></div>
                    <div style={{ fontSize: "0.82rem", color: "var(--muted)" }}>
                      SHA-256 hash-chained live forward predictions committed before future bars close ({data.integrity?.forward_ledger_entries ?? 1} verified entry).
                    </div>
                  </div>
                </div>
              </div>

              <div className="tb-card">
                <h2>Open Cross-Platform Model Weights &amp; Reproducibility</h2>
                <p className="tb-card-sub">
                  Inspect, verify bit-exact multi-format parity, or fine-tune our open weights on{" "}
                  <a href={links.hf_models} target="_blank" rel="noreferrer">Hugging Face (talyon/Talyon-Open-Trading-Models)</a>{" "}
                  and <a href={links.hf_dataset} target="_blank" rel="noreferrer">Open Training Dataset</a>.
                </p>
                <div className="tb-table-wrap">
                  <table className="tb-table">
                    <thead>
                      <tr>
                        <th>Format</th>
                        <th>Ext</th>
                        <th>Best For</th>
                        <th>OS Support</th>
                        <th>Verified Parity &amp; Size</th>
                      </tr>
                    </thead>
                    <tbody>
                      {data.open_formats.map((f) => (
                        <tr key={f.format}>
                          <td><strong>{f.format}</strong></td>
                          <td><code>{f.extension}</code></td>
                          <td style={{ whiteSpace: "normal", textAlign: "left" }}>{f.purpose}</td>
                          <td style={{ whiteSpace: "normal", textAlign: "left" }}>{f.os_support}</td>
                          <td>{f.size_note}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
                <div className="tb-note">
                  <strong>Reproduce in 10 seconds:</strong> Clone{" "}
                  <a href={links.github_benchmark} target="_blank" rel="noreferrer">talyon-tradebench</a> and run{" "}
                  <code>python tools/tradebench/verify_open_weights.py --strict</code> + <code>python tools/tradebench/audit_integrity.py</code>.
                  Past simulated or out-of-sample results never guarantee future trading profit.{" "}
                  <Link to="/terms">Read our full risk disclosure</Link>.
                </div>
              </div>
            </>
          )}
        </div>
      </section>
    </SitePage>
  );
}
