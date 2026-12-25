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
  dummy_exit_baseline_r?: number;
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
    { solver: "Talyon_NexusNano_Distilled", family: "talyon_distilled", composite_score: 46.0, net_r_1x: 18.6, net_r_2x: 12.0, pf: 1.095, sharpe: 0.65, latency_us: 6.8, params: 3898, trades: 2652 },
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

type TabId = "wf" | "tiers" | "gauntlet" | "distill" | "open";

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
            <button type="button" role="tab" className="tb-tab" aria-selected={tab === "distill"} onClick={() => setTab("distill")}>
              4. Distillation &amp; Rust Speed
            </button>
            <button type="button" role="tab" className="tb-tab" aria-selected={tab === "open"} onClick={() => setTab("open")}>
              5. Model Card &amp; Open Weights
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

          {tab === "distill" && (
            <div className="tb-card">
              <h2>Nexus-Nano Distillation Sweep (3,898 Params vs 14,468 Teacher)</h2>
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
                        <td><strong>TradeLM v7 INT8</strong></td>
                        <td style={{ textAlign: "left" }}>Local Financial Chat &amp; Controller LLM</td>
                        <td style={{ textAlign: "left" }}>Dory 2.0 GDP + DeepSeek Engram + Subword BPE</td>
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
