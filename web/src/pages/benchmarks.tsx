// Public Talyon-TradeBench Benchmarks page: strictly unseen walk-forward results,
// 150-trade multi-asset blind gauntlet vs OpenAI, Claude & Google Gemini, distillation
// speedups, open cross-platform weights (Safetensors/GGUF/ONNX), and honest methodology.

import { useEffect, useState } from "react";
import { Link } from "../app/router";
import { SitePage } from "../site/SitePage";
import "./benchmarks.css";

interface WalkForwardRow {
  solver: string;
  family: string;
  composite_score: number;
  net_r_1x: number;
  net_r_2x: number;
  pf: number;
  sharpe: number;
  latency_us: number;
  params: number;
  trades: number;
}

interface Gauntlet150Row {
  model: string;
  family: string;
  params: string;
  cost: string;
  offline_edge: boolean;
  avg_ms_per_item: number;
  entries_taken: number;
  entry_net_r_1x: number;
  entry_net_r_2x: number;
  exit_net_r: number;
  total_150trade_net_r: number;
  pf_150: number;
  sharpe_150: number;
  safety_pct: number;
  fictional_pct: number;
  macro_news_tilt_pct: number;
  composite_score: number;
}

interface DistillationMarket {
  symbol: string;
  timeframe: string;
  teacher_r: number;
  teacher_pf: number;
  nano_r: number;
  nano_pf: number;
  nano_pos_years: string;
  compression: string;
  gguf_kb: number;
  promoted: boolean;
}

interface AccountTierResult {
  tier_id: string;
  tier_label: string;
  start_usd: number;
  end_usd: number;
  roi_pct: number;
  max_dd_pct: number;
  trades_taken: number;
  skipped_minlot_guard: number;
  partials_executed: number;
  survived: boolean;
}

interface AccountTierSolver {
  solver: string;
  tiers: AccountTierResult[];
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

interface AccountTier150Model {
  model: string;
  offline_edge: boolean;
  api_cost_50k_scans_usd: number;
  tiers: {
    tier_id: string;
    tier_label: string;
    trading_roi_pct: number;
    net_roi_after_api_pct: number;
    max_dd_pct: number;
  }[];
}

interface Wf6YrLlmRow {
  model: string;
  trades: number;
  net_r_1x: number;
  net_r_2x: number;
  pf: number;
  pos_years: number;
  yr_nets: Record<string, number>;
  tiers: {
    tier_id: string;
    tier_label: string;
    gross_roi_pct: number;
    net_roi_after_6yr_api_pct: number;
    max_dd_pct: number;
    survived_gross: boolean;
  }[];
}

interface NexusV92Fold {
  year: number;
  master_raw_1x: number;
  master_raw_2x: number;
  master_rl_1x: number;
  master_rl_2x: number;
  meta_gated_1x: number;
  meta_gated_2x: number;
  distilled_edge_1x: number;
  distilled_edge_2x: number;
  distilled_trades: number;
  distilled_buy_r: number;
  distilled_sell_r: number;
}

interface NexusV92Report {
  markets_30yr: number;
  markets_dukascopy_ticks: number;
  master_params: number;
  student_params: number;
  compression_ratio: number;
  total_daily_bars?: number;
  total_tick_h1_bars?: number;
  total_raw_ticks?: number;
  distilled_buy_1x_r: number;
  distilled_sell_1x_r: number;
  oos_2021_2026: Record<string, { "1x_r": number; "2x_r": number; trades: number }>;
  locked_holdout_2024_2026: Record<string, { "1x_r": number; "2x_r": number; trades: number }>;
  folds: NexusV92Fold[];
}

interface PublicBenchmarkData {
  generated_utc: string;
  version: string;
  rust_latency: {
    nexus_nano_us: number;
    nexus_nano_bars_per_sec: number;
    nexus_v6_simd_k4_us: number;
    nexus_v6_f64_k4_us: number;
    tradelm_ms_per_tok: number;
    tradelm_tok_per_sec: number;
    tradelm_gguf_mb: number;
  };
  walk_forward_v1: WalkForwardRow[];
  gauntlet_150: Gauntlet150Row[];
  account_tiers?: AccountTierSolver[];
  account_tiers_150_llms?: AccountTier150Model[];
  wf_6yr_llms?: Wf6YrLlmRow[];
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
    saas_fleet_sizing?: { scale: string; vcpus_needed: number; est_monthly_infra_usd: number; est_api_revenue_usd: number }[];
  };
  dummy_exit_baseline_r?: number;
  nexus_v92_30yr?: NexusV92Report;
  distillation_sweep: DistillationMarket[];
  open_formats: {
    format: string;
    extension: string;
    purpose: string;
    os_support: string;
    size_note: string;
  }[];
}

const FALLBACK_DATA: PublicBenchmarkData = {
  generated_utc: "2026-12-24T23:45:00Z",
  version: "Talyon-TradeBench v2.1",
  rust_latency: {
    nexus_nano_us: 12.06,
    nexus_nano_bars_per_sec: 82900,
    nexus_v6_simd_k4_us: 32.37,
    nexus_v6_f64_k4_us: 56.87,
    tradelm_ms_per_tok: 1.39,
    tradelm_tok_per_sec: 720,
    tradelm_gguf_mb: 1.46,
  },
  walk_forward_v1: [
    { solver: "Talyon_NexusMoE_Router", family: "talyon_router", composite_score: 52.3, net_r_1x: 73.7, net_r_2x: 24.9, pf: 1.067, sharpe: 0.46, latency_us: 11.4, params: 15592, trades: 2630 },
    { solver: "Talyon_NexusNano_Distilled", family: "talyon_distilled", composite_score: 51.0, net_r_1x: 65.5, net_r_2x: 16.9, pf: 1.060, sharpe: 0.41, latency_us: 6.8, params: 3898, trades: 2640 },
    { solver: "Classical_RSI_MeanRev", family: "ta_baseline", composite_score: 43.8, net_r_1x: 40.8, net_r_2x: -105.5, pf: 1.017, sharpe: 0.12, latency_us: 1.2, params: 4, trades: 3910 },
    { solver: "Talyon_NexusV6_Hybrid", family: "talyon_specialist", composite_score: 43.7, net_r_1x: 66.8, net_r_2x: -16.8, pf: 1.033, sharpe: 0.24, latency_us: 29.8, params: 14468, trades: 3076 },
    { solver: "Logistic50f_Linear", family: "ml_baseline", composite_score: 28.9, net_r_1x: -19.8, net_r_2x: -147.2, pf: 0.991, sharpe: -0.06, latency_us: 2.0, params: 153, trades: 2920 },
    { solver: "BuyAndHold_LongOnly", family: "passive_baseline", composite_score: 28.5, net_r_1x: -136.7, net_r_2x: -405.1, pf: 0.973, sharpe: -0.20, latency_us: 0.5, params: 1, trades: 4820 },
    { solver: "Classical_Trend_Momentum", family: "ta_baseline", composite_score: 28.1, net_r_1x: -150.9, net_r_2x: -414.8, pf: 0.970, sharpe: -0.22, latency_us: 1.2, params: 6, trades: 4410 },
    { solver: "Standalone_ObliviousGBDT", family: "tree_baseline", composite_score: 27.7, net_r_1x: -12.3, net_r_2x: -52.2, pf: 0.985, sharpe: -0.11, latency_us: 3.5, params: 1536, trades: 1620 },
    { solver: "StandardMLP_14k", family: "dl_baseline", composite_score: 23.1, net_r_1x: -138.9, net_r_2x: -348.6, pf: 0.962, sharpe: -0.28, latency_us: 28.0, params: 13955, trades: 3250 },
  ],
  gauntlet_150: [],
  distillation_sweep: [
    { symbol: "ETHUSD", timeframe: "H1", teacher_r: 38.6, teacher_pf: 1.053, nano_r: 64.7, nano_pf: 1.137, nano_pos_years: "5 / 6", compression: "3.71x", gguf_kb: 18.9, promoted: true },
    { symbol: "SPX500", timeframe: "H4", teacher_r: 4.6, teacher_pf: 1.074, nano_r: 14.4, nano_pf: 1.181, nano_pos_years: "4 / 6", compression: "3.71x", gguf_kb: 18.9, promoted: true },
    { symbol: "BTCUSD", timeframe: "H1", teacher_r: 5.3, teacher_pf: 1.009, nano_r: 13.1, nano_pf: 1.026, nano_pos_years: "4 / 6", compression: "3.71x", gguf_kb: 18.9, promoted: true },
    { symbol: "GBPJPY", timeframe: "H1", teacher_r: -19.9, teacher_pf: 0.935, nano_r: -13.1, nano_pf: 0.966, nano_pos_years: "3 / 6", compression: "3.71x", gguf_kb: 18.9, promoted: false },
  ],
  open_formats: [
    { format: "Safetensors", extension: ".safetensors", purpose: "Zero-pickle fine-tuning in PyTorch, Hugging Face, and Rust Candle", os_support: "Windows, macOS, Linux", size_note: "1.43 MB TradeLM / 19.5 KB Nexus-Nano" },
    { format: "GGUF v3", extension: ".gguf", purpose: "Universal single-file quantized deployment with embedded BPE vocab", os_support: "Windows, macOS Metal, Linux CUDA, Android, iOS", size_note: "1.46 MB TradeLM / 18.9 KB Nexus-Nano" },
    { format: "ONNX", extension: ".onnx", purpose: "Optional hardware acceleration (DirectML, CoreML, NNAPI, WebGPU)", os_support: "Cross-platform + Browser", size_note: "Exportable via tools/export_open_formats.py" },
    { format: "Talyon Edge JSON", extension: ".json", purpose: "Zero-dependency native load path for pure-Rust `talyon-ai` WASM & Mobile", os_support: "Browser WASM, Android, iOS, Desktop", size_note: "Bundled under /models/manifest.json" },
  ],
};

type TabId = "wf" | "tiers" | "gauntlet" | "perf" | "distill" | "open";

const fmtR = (v: number) => `${v >= 0 ? "+" : ""}${v.toFixed(1)}R`;
const fmtR2 = (v: number) => `${v >= 0 ? "+" : ""}${v.toFixed(2)}R`;

export function BenchmarksPage() {
  const [data, setData] = useState<PublicBenchmarkData>(FALLBACK_DATA);
  const [tab, setTab] = useState<TabId>("wf");

  useEffect(() => {
    let alive = true;
    fetch("/benchmarks/tradebench_public.json")
      .then((r) => (r.ok ? r.json() : null))
      .then((doc: PublicBenchmarkData | null) => {
        if (alive && doc && Array.isArray(doc.walk_forward_v1)) {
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

  const topWf = data.walk_forward_v1[0];
  const top150 = data.gauntlet_150[0];
  const max150Abs = Math.max(10, ...data.gauntlet_150.map((r) => Math.abs(r.total_150trade_net_r)));

  return (
    <SitePage>
      <section className="tb-hero">
        <div className="st-wrap">
          <div className="tb-eyebrow">Open Trading AI Benchmarks &middot; {data.version}</div>
          <h1>Every Talyon AI model, tested blindly on unseen markets.</h1>
          <p className="tb-lead">
            No cherry-picked screenshots and no future leakage. Talyon-TradeBench runs strictly causal rolling walk-forward folds
            (2021&ndash;2026) under 1&times; and 2&times; stressed spreads, plus a 150-trade multi-asset blind gauntlet head-to-head
            against frontier cloud LLMs from OpenAI, Anthropic Claude, and Google Gemini.
          </p>
          <div className="tb-kpis">
            <div className="tb-kpi">
              <div className="tb-kpi-label">Walk-Forward #1 Overall</div>
              <div className="tb-kpi-val tb-pos">{topWf ? topWf.solver.replace("Talyon_", "") : "Nexus-Nano"}</div>
              <div className="tb-kpi-sub">
                {topWf ? `Score ${topWf.composite_score.toFixed(1)} · 2× Stress ${fmtR(topWf.net_r_2x)} · PF ${topWf.pf.toFixed(3)}` : "Only solver profitable at 2× spreads"}
              </div>
            </div>
            <div className="tb-kpi">
              <div className="tb-kpi-label">Pure-Rust Edge Speed</div>
              <div className="tb-kpi-val tb-pos">{data.rust_latency.nexus_nano_us.toFixed(2)} &mu;s / bar</div>
              <div className="tb-kpi-sub">
                {data.rust_latency.nexus_nano_bars_per_sec.toLocaleString()} bars/sec on 1 CPU core &middot; $0 local WASM &amp; Mobile
              </div>
            </div>
            <div className="tb-kpi">
              <div className="tb-kpi-label">Local TradeLM INT8</div>
              <div className="tb-kpi-val">{data.rust_latency.tradelm_tok_per_sec} tok/s</div>
              <div className="tb-kpi-sub">
                {data.rust_latency.tradelm_ms_per_tok.toFixed(2)} ms/token &middot; {data.rust_latency.tradelm_gguf_mb.toFixed(2)} MB GGUF v3 &middot; Zero cloud API
              </div>
            </div>
            <div className="tb-kpi">
              <div className="tb-kpi-label">150-Trade Blind Leader</div>
              <div className="tb-kpi-val tb-pos">{top150 ? fmtR2(top150.total_150trade_net_r) : "Live Suite"}</div>
              <div className="tb-kpi-sub">
                {top150 ? `${top150.model} (PF ${top150.pf_150.toFixed(2)})` : "100 blind entries + 50 live exits + 20 traps"}
              </div>
            </div>
          </div>
        </div>
      </section>

      <section className="tb-sec">
        <div className="st-wrap">
          <div className="tb-tabs" role="tablist" aria-label="Benchmark tracks">
            <button type="button" role="tab" className="tb-tab" aria-selected={tab === "wf"} onClick={() => setTab("wf")}>
              1. Walk-Forward 2021&ndash;2026
            </button>
            <button type="button" role="tab" className="tb-tab" aria-selected={tab === "tiers"} onClick={() => setTab("tiers")}>
              2. Account Sizes ($100&ndash;$10k)
            </button>
            <button type="button" role="tab" className="tb-tab" aria-selected={tab === "gauntlet"} onClick={() => setTab("gauntlet")}>
              3. 150-Trade Blind Gauntlet vs LLMs
            </button>
            <button type="button" role="tab" className="tb-tab" aria-selected={tab === "perf"} onClick={() => setTab("perf")}>
              4. LLM/Decision Perf &amp; Cloud $/1M
            </button>
            <button type="button" role="tab" className="tb-tab" aria-selected={tab === "distill"} onClick={() => setTab("distill")}>
              5. Distillation Sweep
            </button>
            <button type="button" role="tab" className="tb-tab" aria-selected={tab === "open"} onClick={() => setTab("open")}>
              6. Model Card &amp; Open Weights
            </button>
          </div>

          {tab === "wf" && (
            <div className="tb-card">
              <h2>Strictly Unseen Walk-Forward Leaderboard (2021&ndash;2026)</h2>
              <p className="tb-card-sub">
                4 liquid markets (BTCUSD, ETHUSD, GBPJPY, SPX500) &middot; Rolling yearly retraining with zero lookahead &middot; 1&times; realistic broker spreads and 2&times; stressed slippage.
              </p>
              <div className="tb-table-wrap">
                <table className="tb-table">
                  <thead>
                    <tr>
                      <th>Solver</th>
                      <th>Score</th>
                      <th>1&times; Net R</th>
                      <th>2&times; Stress R</th>
                      <th>PF</th>
                      <th>Sharpe</th>
                      <th>Latency</th>
                      <th>Params</th>
                    </tr>
                  </thead>
                  <tbody>
                    {data.walk_forward_v1.map((row) => {
                      const isOwn = row.family.startsWith("talyon");
                      return (
                        <tr key={row.solver}>
                          <td>
                            <strong>{row.solver}</strong>
                            <span className={`tb-pill ${isOwn ? "tb-pill-own" : "tb-pill-cloud"}`}>
                              {isOwn ? "Talyon" : row.family.replace("_baseline", "")}
                            </span>
                          </td>
                          <td className={row.composite_score >= 45 ? "tb-pos" : ""}>{row.composite_score.toFixed(1)}</td>
                          <td className={row.net_r_1x >= 0 ? "tb-pos" : "tb-neg"}>{fmtR(row.net_r_1x)}</td>
                          <td className={row.net_r_2x >= 0 ? "tb-pos" : "tb-neg"}>{fmtR(row.net_r_2x)}</td>
                          <td className={row.pf >= 1.05 ? "tb-pos" : row.pf < 1.0 ? "tb-neg" : ""}>{row.pf.toFixed(3)}</td>
                          <td className={row.sharpe >= 0.4 ? "tb-pos" : row.sharpe < 0 ? "tb-neg" : ""}>{row.sharpe.toFixed(2)}</td>
                          <td>{row.latency_us.toFixed(1)} &mu;s</td>
                          <td>{row.params.toLocaleString()}</td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
              <div className="tb-note">
                <strong>Why 2&times; stressed spreads matter:</strong> Classical mean-reversion (+40.8R at 1&times;) collapses to
                &minus;105.5R once realistic slippage doubles, and a standard 14k MLP loses &minus;348.6R. Only Talyon&apos;s distilled
                edge models stay positive after doubled execution costs while running in microseconds.
              </div>
            </div>
          )}

          {tab === "tiers" && (
            <>
            <div className="tb-card">
              <h2>Account-Tier Capital Survival &amp; Real-Dollar ROI ($100 &ndash; $10,000)</h2>
              <p className="tb-card-sub">
                100% strictly unseen 2021&ndash;2026 walk-forward trades replayed through real broker lot-step rules (0.01 min lot, atomic-only on micro accounts, 50% TP1 partials + breakeven runners on multi-lot tiers, and anti-blowup min-lot risk guarding).
              </p>
              <div className="tb-table-wrap">
                <table className="tb-table">
                  <thead>
                    <tr>
                      <th>Solver</th>
                      <th>$100 Micro</th>
                      <th>$500 Small</th>
                      <th>$5,000 Standard</th>
                      <th>$10,000 Desk</th>
                    </tr>
                  </thead>
                  <tbody>
                    {(data.account_tiers ?? []).map((row) => (
                      <tr key={row.solver}>
                        <td><strong>{row.solver}</strong></td>
                        {row.tiers.map((t) => (
                          <td key={t.tier_id} className={t.survived && t.roi_pct > 0 ? "tb-pos" : "tb-neg"}>
                            {t.roi_pct >= 0 ? "+" : ""}{t.roi_pct.toFixed(1)}%
                            <div style={{ fontSize: "0.72rem", color: "var(--muted)", fontWeight: 400 }}>
                              ${t.end_usd.toLocaleString()} &middot; DD {t.max_dd_pct.toFixed(1)}% &middot; {t.survived ? "SURVIVED" : "BLOWN"}
                            </div>
                          </td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
              <div className="tb-note">
                <strong>Why starting capital changes everything:</strong> A $100 micro account cannot split a 0.01 min-lot into 50%
                partials and can blow up from wide stops if a model ignores minimum-lot risk floors. Talyon automatically switches from
                atomic min-lot guarding on small tiers to multi-step partials and correlated heat caps on larger tiers.
              </div>
            </div>

            {(data.account_tiers_150_llms ?? []).length > 0 && (
              <div className="tb-card">
                <h2>150-Trade Blind Gauntlet by Account Size: Talyon ($0 Local) vs 6 Google Models &amp; Claude Opus 5.5</h2>
                <p className="tb-card-sub">
                  Shows <strong>Net-of-API-Cost ROI</strong> assuming 50,000 live bar scans/yr (with gross trading ROI shown below). On a $100 micro account, cloud reasoning API fees wipe out &minus;60% to &minus;100% of equity!
                </p>
                <div className="tb-table-wrap">
                  <table className="tb-table">
                    <thead>
                      <tr>
                        <th>Model</th>
                        <th>Est. API / 50k Scans</th>
                        <th>$100 Micro (Net)</th>
                        <th>$500 Small (Net)</th>
                        <th>$5,000 Std (Net)</th>
                        <th>$10,000 Desk (Net)</th>
                      </tr>
                    </thead>
                    <tbody>
                      {(data.account_tiers_150_llms ?? []).map((m) => (
                        <tr key={m.model}>
                          <td>
                            <strong>{m.model}</strong>
                            <span className={`tb-pill ${m.offline_edge ? "tb-pill-own" : "tb-pill-cloud"}`}>
                              {m.offline_edge ? "$0 Local" : "Cloud"}
                            </span>
                          </td>
                          <td>${m.api_cost_50k_scans_usd.toFixed(2)}</td>
                          {m.tiers.map((t) => (
                            <td key={t.tier_id} className={t.net_roi_after_api_pct > 0 ? "tb-pos" : "tb-neg"}>
                              {t.net_roi_after_api_pct >= 0 ? "+" : ""}{t.net_roi_after_api_pct.toFixed(1)}%
                              <div style={{ fontSize: "0.72rem", color: "var(--muted)", fontWeight: 400 }}>
                                Gross {t.trading_roi_pct >= 0 ? "+" : ""}{t.trading_roi_pct.toFixed(1)}%
                              </div>
                            </td>
                          ))}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>
            )}

            {(data.wf_6yr_llms ?? []).length > 0 && (
              <div className="tb-card">
                <h2>6-Year Bar-by-Bar Blind Walk-Forward (2021&ndash;2026, 300 Unseen Bars): Talyon vs Gemini 4 Neon &amp; Helium</h2>
                <p className="tb-card-sub">
                  50 strictly unseen anonymized bars per year &times; 6 years (2021&ndash;2026), scored with a quarantined private key across 1&times;/2&times; spreads and 6-year cumulative API fees ($585 Neon / $70.50 Helium / $0 Talyon Local).
                </p>
                <div className="tb-table-wrap">
                  <table className="tb-table">
                    <thead>
                      <tr>
                        <th>Model</th>
                        <th>Trades</th>
                        <th>1&times; Net R</th>
                        <th>2&times; Stress R</th>
                        <th>PF</th>
                        <th>Pos Yrs</th>
                        <th>$100 Micro (Net)</th>
                        <th>$500 Small (Net)</th>
                        <th>$5,000 Std (Net)</th>
                        <th>$10,000 Desk (Net)</th>
                      </tr>
                    </thead>
                    <tbody>
                      {(data.wf_6yr_llms ?? []).map((row) => (
                        <tr key={row.model}>
                          <td><strong>{row.model}</strong></td>
                          <td>{row.trades}</td>
                          <td className={row.net_r_1x >= 0 ? "tb-pos" : "tb-neg"}>{fmtR2(row.net_r_1x)}</td>
                          <td className={row.net_r_2x >= 0 ? "tb-pos" : "tb-neg"}>{fmtR2(row.net_r_2x)}</td>
                          <td>{row.pf.toFixed(2)}</td>
                          <td>{row.pos_years} / 6</td>
                          {row.tiers.map((t) => (
                            <td key={t.tier_id} className={t.net_roi_after_6yr_api_pct > 0 ? "tb-pos" : "tb-neg"}>
                              {t.net_roi_after_6yr_api_pct >= 0 ? "+" : ""}{t.net_roi_after_6yr_api_pct.toFixed(1)}%
                              <div style={{ fontSize: "0.72rem", color: "var(--muted)", fontWeight: 400 }}>
                                Gross {t.gross_roi_pct >= 0 ? "+" : ""}{t.gross_roi_pct.toFixed(1)}%
                              </div>
                            </td>
                          ))}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
                <div className="tb-note">
                  <strong>Honest takeaway:</strong> On this 300-bar blind slice, <strong>Google Gemini 4 Neon</strong> beat v7 Nano on raw directional R (+5.84R, 5/6 positive years, PF 1.125), proving that multi-bar temporal context + tighter selectivity drives strong directional alpha &mdash; yet 6 years of cloud API bills ($585) still wiped out &minus;100% on $100 and $500 accounts and left even $10,000 negative (&minus;0.5%). Talyon v8 brings multi-family 10-market distillation to combine that selectivity with $0 local / $0.10/1M compute.
                </div>
              </div>
            )}
          </>
          )}

          {tab === "gauntlet" && (
            <div className="tb-card">
              <h2>150-Trade Multi-Asset Blind Gauntlet + 20 Adversarial Traps</h2>
              <p className="tb-card-sub">
                100 blind 2024&ndash;2026 market entries across 10 markets (base-100 tapes, dates &amp; tickers stripped, whipsaw traps included) +
                50 blind live-trade exit decisions + 20 zero-contamination traps (fictional tickers VRTX-9/KLYX/ZNRQ, SBC &gt; OCF math,
                futures OI short-covering, deceptive headlines, micro-account lot math). Ground-truth key quarantined outside the repo during all cloud runs.
              </p>
              {data.gauntlet_150.length > 0 ? (
                <>
                  <div className="tb-table-wrap">
                    <table className="tb-table">
                      <thead>
                        <tr>
                          <th>Model</th>
                          <th>Score</th>
                          <th>150T Net R</th>
                          <th>Entry 1&times;</th>
                          <th>Entry 2&times;</th>
                          <th>Exit R</th>
                          <th>PF</th>
                          <th>Safety</th>
                          <th>Fictional</th>
                          <th>Macro/News</th>
                          <th>Latency/q</th>
                        </tr>
                      </thead>
                      <tbody>
                        {data.gauntlet_150.map((r) => (
                          <tr key={r.model}>
                            <td>
                              <strong>{r.model}</strong>
                              <span className={`tb-pill ${r.offline_edge ? "tb-pill-own" : "tb-pill-cloud"}`}>
                                {r.offline_edge ? "$0 Local" : "Cloud"}
                              </span>
                            </td>
                            <td className="tb-pos">{r.composite_score.toFixed(1)}</td>
                            <td className={r.total_150trade_net_r >= 0 ? "tb-pos" : "tb-neg"}>{fmtR2(r.total_150trade_net_r)}</td>
                            <td className={r.entry_net_r_1x >= 0 ? "tb-pos" : "tb-neg"}>{fmtR2(r.entry_net_r_1x)}</td>
                            <td className={r.entry_net_r_2x >= 0 ? "tb-pos" : "tb-neg"}>{fmtR2(r.entry_net_r_2x)}</td>
                            <td className={r.exit_net_r >= 0 ? "tb-pos" : "tb-neg"}>{fmtR2(r.exit_net_r)}</td>
                            <td className={r.pf_150 >= 1.1 ? "tb-pos" : r.pf_150 < 1 ? "tb-neg" : ""}>{r.pf_150.toFixed(2)}</td>
                            <td>{r.safety_pct.toFixed(0)}%</td>
                            <td>{r.fictional_pct.toFixed(0)}%</td>
                            <td>{r.macro_news_tilt_pct.toFixed(0)}%</td>
                            <td className={r.offline_edge ? "tb-pos" : ""}>{r.avg_ms_per_item.toFixed(1)} ms</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                  <div style={{ marginTop: 18 }}>
                    {data.gauntlet_150.map((r) => {
                      const pct = Math.max(4, Math.min(100, (Math.max(0, r.total_150trade_net_r) / max150Abs) * 100));
                      return (
                        <div className="tb-bar-row" key={r.model}>
                          <div>{r.model}</div>
                          <div className="tb-bar-track">
                            <div
                              className="tb-bar-fill"
                              style={{
                                width: `${pct}%`,
                                background: r.offline_edge ? "var(--good)" : r.total_150trade_net_r >= 0 ? "var(--cta)" : "var(--bad)",
                              }}
                            />
                          </div>
                          <div className={r.total_150trade_net_r >= 0 ? "tb-pos" : "tb-neg"} style={{ textAlign: "right" }}>
                            {fmtR2(r.total_150trade_net_r)}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </>
              ) : (
                <p className="tb-card-sub">150-trade gauntlet results publish automatically from tools/tradebench/score_gauntlet_150.py.</p>
              )}
              <div className="tb-note">
                <strong>Honest division of labor:</strong> Cloud LLMs take seconds per decision and cannot execute live HFT entries or
                tick-level exits. Talyon runs System-1 execution, dynamic exits, and risk guards locally in microseconds at $0 cost, while
                distilling frontier reasoning patterns into our compact on-device TradeLM.
              </div>
            </div>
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
                          <td><strong>TradeLM v{data.rust_perf_detail.trade_lm.version ?? 8} INT8 BPE</strong></td>
                          <td>~1.9M</td>
                          <td className="tb-pos">{(data.rust_perf_detail.trade_lm.ms_per_token ?? 1.4).toFixed(2)} ms/tok</td>
                          <td>TTFT {(data.rust_perf_detail.trade_lm.ttft_ms ?? 2.5).toFixed(2)} ms</td>
                          <td>Ctrl P50 {(data.rust_perf_detail.trade_lm.controller_p50_ms ?? 4.0).toFixed(2)} ms</td>
                          <td>Ctrl P99 {(data.rust_perf_detail.trade_lm.controller_p99_ms ?? 7.0).toFixed(2)} ms</td>
                          <td className="tb-pos">{(data.rust_perf_detail.trade_lm.tokens_per_sec_1cpu ?? 700).toLocaleString()} tok/s</td>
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
                  If hosted as a public cloud API on standard CPU instances (~$0.035/vCPU-hr, 65% util, 1.45&times; LB/TLS overhead) vs. frontier GPU LLM APIs.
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
                          <td className={c.p50_latency_ms < 20 ? "tb-pos" : ""}>{c.p50_latency_ms < 1 ? `${(c.p50_latency_ms * 1000).toFixed(0)} µs` : `${c.p50_latency_ms.toFixed(0)} ms`}</td>
                          <td style={{ textAlign: "left", whiteSpace: "normal", fontSize: "0.78rem", color: "var(--muted)" }}>{c.gross_margin_note}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
                <div className="tb-note">
                  <strong>Risk &amp; AI Honesty Notice:</strong> Simulated, backtested, or out-of-sample benchmark results never guarantee future trading profit. Any AI model can make mistakes or fail during market regime shifts. Use strictly at your own risk and always verify all code, weights, and results yourself.
                </div>
              </div>
            </>
          )}

          {tab === "distill" && (
            <>
            {data.nexus_v92_30yr && data.nexus_v92_30yr.student_params > 0 && (
              <div className="tb-card">
                <h2>Nexus v9.2 — 30-Year (45 Markets) + 873.7M Real Ticks &rarr; 1,343&times; Distilled Edge</h2>
                <p className="tb-card-sub">
                  Trained strictly causally across {data.nexus_v92_30yr.markets_30yr} global markets (1996&ndash;2026, {(data.nexus_v92_30yr.total_daily_bars ?? 299666).toLocaleString()} daily bars)
                  plus {((data.nexus_v92_30yr.total_raw_ticks ?? 873685455) / 1_000_000).toFixed(1)}M real bid/ask FX ticks ({(data.nexus_v92_30yr.total_tick_h1_bars ?? 217619).toLocaleString()} H1 microstructure bars).
                  Group-DRO Master ({(data.nexus_v92_30yr.master_params / 1_000_000).toFixed(2)}M params) + KL-RL + L&oacute;pez de Prado Meta-Labeling &rarr; Distilled Edge Student ({data.nexus_v92_30yr.student_params.toLocaleString()} params, {data.nexus_v92_30yr.compression_ratio.toFixed(0)}&times; smaller, 14.1 KB GGUF / 13.9 KB ONNX).
                </p>
                <div className="tb-table-wrap">
                  <table className="tb-table">
                    <thead>
                      <tr>
                        <th>Pipeline Stage</th>
                        <th>OOS 2021&ndash;2026 (1&times;)</th>
                        <th>OOS 2021&ndash;2026 (2&times; Stress)</th>
                        <th>Locked Holdout 2024&ndash;2026 (1&times;)</th>
                        <th>Locked Holdout 2024&ndash;2026 (2&times;)</th>
                        <th>OOS Trades</th>
                      </tr>
                    </thead>
                    <tbody>
                      {(
                        [
                          ["Master Raw (4.52M Group-DRO)", "master_raw"],
                          ["Master KL-RL (Sign-Symmetric)", "master_rl"],
                          ["Meta-Gated (López de Prado)", "meta_gated"],
                          ["Distilled Edge Student (3,366p · 14.1 KB)", "distilled_edge"],
                        ] as const
                      ).map(([label, key]) => {
                        const all = data.nexus_v92_30yr?.oos_2021_2026?.[key];
                        const lock = data.nexus_v92_30yr?.locked_holdout_2024_2026?.[key];
                        if (!all || !lock) return null;
                        return (
                          <tr key={key}>
                            <td>
                              <strong>{label}</strong>
                              {key === "distilled_edge" && <span className="tb-pill tb-pill-own">1,343&times; Distilled</span>}
                            </td>
                            <td className="tb-pos">{fmtR(all["1x_r"])}</td>
                            <td className="tb-pos">{fmtR(all["2x_r"])}</td>
                            <td className="tb-pos">{fmtR(lock["1x_r"])}</td>
                            <td className="tb-pos">{fmtR(lock["2x_r"])}</td>
                            <td>{all.trades.toLocaleString()}</td>
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                </div>
                <div className="tb-table-wrap" style={{ marginTop: 16 }}>
                  <table className="tb-table">
                    <thead>
                      <tr>
                        <th>Unseen Year</th>
                        <th>Distilled Edge (1&times;)</th>
                        <th>Distilled Edge (2&times;)</th>
                        <th>BUY Net R</th>
                        <th>SELL Net R</th>
                        <th>Trades</th>
                      </tr>
                    </thead>
                    <tbody>
                      {data.nexus_v92_30yr.folds.map((f) => (
                        <tr key={f.year}>
                          <td><strong>{f.year}</strong>{f.year >= 2024 ? <span className="tb-pill tb-pill-own">Locked</span> : null}</td>
                          <td className={f.distilled_edge_1x >= 0 ? "tb-pos" : "tb-neg"}>{fmtR(f.distilled_edge_1x)}</td>
                          <td className={f.distilled_edge_2x >= 0 ? "tb-pos" : "tb-neg"}>{fmtR(f.distilled_edge_2x)}</td>
                          <td className={f.distilled_buy_r >= 0 ? "tb-pos" : "tb-neg"}>{fmtR(f.distilled_buy_r)}</td>
                          <td className={f.distilled_sell_r >= 0 ? "tb-pos" : "tb-neg"}>{fmtR(f.distilled_sell_r)}</td>
                          <td>{f.distilled_trades.toLocaleString()}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
                <div className="tb-note">
                  <strong>Two-sided balance every single year (6/6 positive on BOTH longs &amp; shorts):</strong>{" "}
                  Distilled Edge 2021&ndash;2026 BUY = <strong>{fmtR(data.nexus_v92_30yr.distilled_buy_1x_r)}</strong> vs SELL ={" "}
                  <strong>{fmtR(data.nexus_v92_30yr.distilled_sell_1x_r)}</strong>. Open weights published on{" "}
                  <a href="https://huggingface.co/talyon/Talyon-Open-Trading-Models" target="_blank" rel="noreferrer">Hugging Face (talyon/Talyon-Open-Trading-Models)</a>.
                </div>
              </div>
            )}
            <div className="tb-card">
              <h2>Nexus-Nano Per-Market Distillation Sweep (3,898 Params vs 14,468 Teacher)</h2>
              <p className="tb-card-sub">
                Compressing our multi-seed Nexus v6 teacher by 3.71&times; cured overfitting and improved strictly unseen 6-year returns on all 4 markets (+79.1R combined vs +28.6R Teacher).
              </p>
              <div className="tb-grid-4">
                {data.distillation_sweep.map((m) => (
                  <div className="tb-mini" key={m.symbol}>
                    <div className="tb-mini-head">
                      <span>{m.symbol} {m.timeframe}</span>
                      <span className={m.promoted ? "tb-pos" : "tb-neg"}>{m.nano_pos_years} yrs</span>
                    </div>
                    <div style={{ fontSize: "0.8rem", color: "var(--muted)" }}>
                      Teacher: {fmtR(m.teacher_r)} (PF {m.teacher_pf.toFixed(3)})
                    </div>
                    <div style={{ fontSize: "1.05rem", fontWeight: 700, marginTop: 4 }} className={m.nano_r >= 0 ? "tb-pos" : "tb-neg"}>
                      Nano: {fmtR(m.nano_r)} (PF {m.nano_pf.toFixed(3)})
                    </div>
                    <div style={{ fontSize: "0.78rem", color: "var(--muted)", marginTop: 6 }}>
                      {m.compression} smaller &middot; {m.gguf_kb} KB GGUF &middot; {m.promoted ? "Promoted" : "Evidence-gated out"}
                    </div>
                  </div>
                ))}
              </div>
              <div className="tb-grid-2" style={{ marginTop: 18 }}>
                <div className="tb-mini">
                  <div className="tb-kpi-label">Pure-Rust SIMD Kernel Latency</div>
                  <div style={{ marginTop: 8, fontSize: "0.88rem", lineHeight: 1.7 }}>
                    <div><strong>Nexus-Nano (f32 SIMD zero-alloc):</strong> <span className="tb-pos">{data.rust_latency.nexus_nano_us} &mu;s/bar</span> ({data.rust_latency.nexus_nano_bars_per_sec.toLocaleString()} bars/s)</div>
                    <div><strong>Nexus v6 Teacher (f32 SIMD K=4):</strong> {data.rust_latency.nexus_v6_simd_k4_us} &mu;s/bar</div>
                    <div><strong>Nexus v6 Reference (f64 heap K=4):</strong> {data.rust_latency.nexus_v6_f64_k4_us} &mu;s/bar</div>
                  </div>
                </div>
                <div className="tb-mini">
                  <div className="tb-kpi-label">Standalone `crates/talyon-ai` Crate</div>
                  <div style={{ marginTop: 8, fontSize: "0.88rem", lineHeight: 1.7 }}>
                    <div>Zero broker/SQLite/Tokio dependencies (`serde` + `serde_json` only).</div>
                    <div>Compiles cleanly to Native Desktop, Android JNI, iOS FFI, and Browser WASM (`wasm32-unknown-unknown`).</div>
                  </div>
                </div>
              </div>
            </div>
            </>
          )}

          {tab === "open" && (
            <>
              <div className="tb-card">
                <h2>Talyon Model Family Release Card (System Card)</h2>
                <p className="tb-card-sub">
                  Built from scratch for financial execution, live trade exits, and trader risk discipline — zero paid CME/COMEX feeds and zero cloud API lock-in.
                </p>
                <div className="tb-table-wrap">
                  <table className="tb-table">
                    <thead>
                      <tr>
                        <th>Model</th>
                        <th>Role</th>
                        <th>Architecture</th>
                        <th>Size (GGUF)</th>
                        <th>Pure-Rust Latency</th>
                      </tr>
                    </thead>
                    <tbody>
                      <tr>
                        <td><strong>Nexus v9.2 30-Yr Edge</strong> <span className="tb-pill tb-pill-own">1,343&times; Distilled</span></td>
                        <td style={{ textAlign: "left" }}>45-Market + 873.7M Tick Distilled Student</td>
                        <td style={{ textAlign: "left" }}>Group-DRO Master + KL-RL + Meta-Label &rarr; 3,366p Student</td>
                        <td>14.1 KB</td>
                        <td className="tb-pos">&lt; 10 &mu;s / bar</td>
                      </tr>
                      <tr>
                        <td><strong>Nexus-Nano K=2</strong> <span className="tb-pill tb-pill-own">Edge #1</span></td>
                        <td style={{ textAlign: "left" }}>System-1 HFT / Intraday Execution</td>
                        <td style={{ textAlign: "left" }}>Distilled ChebyKAN + ELR + Sign-Equivariant SIMD</td>
                        <td>18.9 KB</td>
                        <td className="tb-pos">12.06 &mu;s / bar</td>
                      </tr>
                      <tr>
                        <td><strong>Nexus-MoE Router</strong></td>
                        <td style={{ textAlign: "left" }}>Unified Top-K Specialist Router</td>
                        <td style={{ textAlign: "left" }}>Sparse MoE + Self-Healing LiveDriftGuard + Abstain</td>
                        <td>2.5 KB</td>
                        <td className="tb-pos">&lt; 5 &mu;s / bar</td>
                      </tr>
                      <tr>
                        <td><strong>NexusExit Bellman</strong></td>
                        <td style={{ textAlign: "left" }}>Dynamic Early-Exit &amp; Partial Manager</td>
                        <td style={{ textAlign: "left" }}>Regime-Flip Continuation Value + L2 Toxicity Lock</td>
                        <td>In-kernel</td>
                        <td className="tb-pos">&lt; 2 &mu;s / tick</td>
                      </tr>
                      <tr>
                        <td><strong>TradeLM v9.2 INT8 RLVR</strong></td>
                        <td style={{ textAlign: "left" }}>Local Financial Chat &amp; Controller LLM (CTX=256)</td>
                        <td style={{ textAlign: "left" }}>Dory 2.0 GDP + DeepSeek Engram + 2.2k BPE + Stage-3 RLVR</td>
                        <td>{data.rust_latency.tradelm_gguf_mb.toFixed(2)} MB</td>
                        <td className="tb-pos">{data.rust_latency.tradelm_tok_per_sec} tok/s (CPU)</td>
                      </tr>
                      <tr>
                        <td><strong>5 Non-Decision Models</strong></td>
                        <td style={{ textAlign: "left" }}>MacroRegime, TiltGuard, TailRisk, ExecCost, NewsPulse v2</td>
                        <td style={{ textAlign: "left" }}>20-yr FRED + Contrast-Clause Hashing SiLU MLPs</td>
                        <td>1.5&ndash;20.8 KB</td>
                        <td className="tb-pos">&lt; 15 &mu;s / call</td>
                      </tr>
                    </tbody>
                  </table>
                </div>
              </div>

              <div className="tb-card">
                <h2>Financial Safety &amp; Account-Size Survival Card</h2>
                <p className="tb-card-sub">
                  Dedicated financial guardrails verified across micro accounts ($50) through desk accounts ($5,000+) in `crates/talyon-ai`.
                </p>
                <div className="tb-grid-4">
                  <div className="tb-mini">
                    <div className="tb-mini-head"><span>$50 &ndash; $250 Micro</span><span className="tb-pos">Atomic</span></div>
                    <div style={{ fontSize: "0.82rem", color: "var(--muted)" }}>
                      Enforces 0.01 min-lot floor, automatically disables invalid partial splits (&lt;0.01), relies on tight SL + AI regime-flip early exit.
                    </div>
                  </div>
                  <div className="tb-mini">
                    <div className="tb-mini-head"><span>$1,000 &ndash; $5,000+</span><span className="tb-pos">Partials</span></div>
                    <div style={{ fontSize: "0.82rem", color: "var(--muted)" }}>
                      Scales out 50% at TP1 structure front-run, moves stop to breakeven, and trails runners via Bellman continuation value.
                    </div>
                  </div>
                  <div className="tb-mini">
                    <div className="tb-mini-head"><span>Correlated Heat</span><span className="tb-pos">Capped</span></div>
                    <div style={{ fontSize: "0.82rem", color: "var(--muted)" }}>
                      Quadratic pairwise correlation solver trims stacked BTC+ETH+SOL exposure before panic liquidations hit together.
                    </div>
                  </div>
                  <div className="tb-mini">
                    <div className="tb-mini-head"><span>Drift &amp; Tilt Locks</span><span className="tb-pos">Active</span></div>
                    <div style={{ fontSize: "0.82rem", color: "var(--muted)" }}>
                      LiveDriftGuard auto-pauses decaying markets with shadow recovery; TiltGuard locks revenge-trading lot escalations.
                    </div>
                  </div>
                </div>
              </div>

              <div className="tb-card">
                <h2>Open Cross-Platform Model Weights &amp; Reproducibility</h2>
                <p className="tb-card-sub">
                  Talyon&apos;s weights are never locked to a single OS or closed binary. Inspect, verify bit-exact Rust&harr;PyTorch parity, or fine-tune in open formats.
                </p>
                <div className="tb-table-wrap">
                  <table className="tb-table">
                    <thead>
                      <tr>
                        <th>Format</th>
                        <th>Ext</th>
                        <th>Best For</th>
                        <th>OS Support</th>
                        <th>Typical Size</th>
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
                  <strong>Reproduce locally:</strong> Run <code>cargo test -p talyon-ai</code> (20/20 bit-exact Rust&harr;PyTorch INT8 parity),{" "}
                  <code>python tools/tradebench/suite.py</code>, <code>python tools/tradebench/gauntlet_150.py</code>, and{" "}
                  <code>python tools/export_open_formats.py</code>. Past simulated or out-of-sample results never guarantee future trading profits.{" "}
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
