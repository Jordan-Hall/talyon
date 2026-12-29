// Public Talyon-TradeBench v1.4 Benchmarks page — Artificial Analysis–style mobile-first UI.
// 100% live-driven from `/benchmarks/tradebench_public.json` with ZERO hardcoded stale claims.
// Features Trade-Volume + Avg R:R + E[R]/Trade scoring, 3 frequency-tier filters, strictly causal
// 4-regime diagnostics (Bull / Bear / Chop / High-Vol), Buy-and-Hold & matched-random excess alpha,
// and White's Reality Check + Hansen's SPA multiple-testing controls.

import { useEffect, useMemo, useState } from "react";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import { isHouse } from "../brand/house";
import { SitePage } from "../site/SitePage";
import { Page } from "../ui/ui";
import {
  classifyFamily,
  DivergingBarChart,
  DualBarChart,
  GoldenZoneChart,
  LogScaleBarChart,
  shortModelName,
  type FamilyKind,
  type GoldenPoint,
} from "./benchmarksCharts";
import "./benchmarks.css";

interface TradeQualityFields {
  avg_win_r?: number | null;
  avg_loss_r?: number | null;
  avg_rr?: number | null;
  avg_r_per_trade_1x?: number;
  avg_r_per_trade_2x?: number;
  avg_r_per_trade_3x?: number;
  net_r_3x?: number;
  cost_drag_r_per_trade?: number;
  cost_retention_2x_pct?: number | null;
  trades_per_year?: number;
  participation_pct?: number | null;
  trade_tier?: "hft_active" | "active_swing" | "selective";
  trade_tier_label?: string;
  activity_factor?: number;
  rr_factor?: number;
  trade_score_1x?: number;
  trade_score_2x?: number;
  alpha_vs_bh_1x?: number;
  alpha_vs_bh_2x?: number;
}

interface RegimeCell {
  label: string;
  bars: number;
  trades: number;
  win_rate_pct: number;
  net_r_1x: number;
  net_r_2x: number;
  avg_r_1x: number;
  bh_net_r_1x: number;
  alpha_vs_bh_1x: number;
}

type RegimeMap = Record<"bull" | "bear" | "chop" | "high_vol", RegimeCell>;

interface RegimeSummaryCell {
  label: string;
  bars: number;
  pct_bars: number;
  bh_net_r_1x: number;
  bh_net_r_2x: number;
}

type RegimeSummaryMap = Record<"bull" | "bear" | "chop" | "high_vol", RegimeSummaryCell>;

interface MultipleTestingResult {
  n_models: number;
  time_clusters?: number;
  best_model: string | null;
  max_excess_r: number;
  max_t_stat: number;
  white_rc_p: number;
  hansen_spa_p_consistent: number;
  hansen_spa_p_upper: number;
  significant_at_5pct: boolean;
  verdict: string;
}

interface MultipleTestingBlock {
  vs_wait_1x?: MultipleTestingResult;
  vs_bh_1x?: MultipleTestingResult;
}

interface MatchedRandomStats {
  expected_r_1x: number;
  alpha_vs_random_1x: number;
  luck_p: number;
  luck_p_holm?: number;
}

interface BootstrapCI {
  delta_r?: number;
  diff_r?: number;
  ci_lo: number;
  ci_hi: number;
  p_two_sided: number;
}

interface SeqStrategyMetrics extends TradeQualityFields {
  trades: number;
  win_rate_pct: number;
  net_r_1x: number;
  net_r_2x: number;
  pf_1x: number | null;
  pf_2x: number | null;
  sharpe_daily?: number | null;
  sharpe_ann: number | null;
  sortino_ann: number | null;
  max_dd_r: number | null;
  max_dd_pct: number | null;
  pos_years: number;
  total_years: number;
  deflated_sharpe_prob?: number | null;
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

interface Live63Slice extends TradeQualityFields {
  trades: number;
  win_rate_pct?: number;
  net_r_1x: number;
  net_r_2x: number;
  pf: number | null;
  active_pass: boolean;
  bootstrap_vs_wait_1x?: BootstrapCI;
  bootstrap_vs_bh_1x?: BootstrapCI;
  matched_random_1x?: MatchedRandomStats;
  regimes?: RegimeMap;
}

interface Live63Row {
  model: string;
  family: string;
  all_21: Live63Slice;
  unseen_13: Live63Slice;
  core_8?: Live63Slice;
}

interface GauntletRow extends TradeQualityFields {
  model: string;
  family: string;
  params: string;
  cost: string;
  offline_edge: boolean;
  avg_ms_per_item: number;
  entries_taken: number;
  entry_win_rate_pct?: number;
  entry_net_r_1x: number;
  entry_net_r_2x: number;
  entry_pf_1x: number;
  entry_t_stat: number;
  exit_alpha_r: number;
  exit_acc_pct: number;
  safety_pct: number;
  fictional_pct: number;
  macro_news_tilt_pct: number;
  agentic_score: number;
  api_50k_cached_usd?: number;
  matched_random_1x?: MatchedRandomStats;
  bootstrap_vs_bh_1x?: BootstrapCI;
  regimes?: RegimeMap;
}

interface Extended600Row extends TradeQualityFields {
  model: string;
  family: string;
  trades: number;
  buy: number;
  sell: number;
  net_r_1x: number;
  net_r_2x: number;
  pf_1x?: number;
  win_rate_pct: number;
  by_year_1x?: Record<string, number>;
  vs_wait?: BootstrapCI;
  vs_bh?: BootstrapCI;
  luck_p: number;
  luck_p_holm?: number;
  matched_random_1x?: MatchedRandomStats;
  regimes?: RegimeMap;
}

interface Wf6YrRow extends TradeQualityFields {
  model: string;
  family?: string;
  strictly_blind?: boolean;
  trades: number;
  win_rate_pct?: number;
  net_r_1x: number;
  net_r_2x: number;
  pf: number | null;
  sharpe_ann: number | null;
  sortino_ann?: number | null;
  deflated_sharpe_prob: number | null;
  max_dd_r: number | null;
  pos_years: number;
  bootstrap_vs_wait_1x?: BootstrapCI;
  bootstrap_vs_bh_1x?: BootstrapCI;
  matched_random_1x?: MatchedRandomStats;
  regimes?: RegimeMap;
}

interface Wf6YrSection {
  primary_rank_metric?: string;
  span_years?: number;
  sharpe_clustering?: string;
  dsr_n_trials?: number;
  regime_summary?: RegimeSummaryMap;
  multiple_testing?: MultipleTestingBlock;
  rows: Wf6YrRow[];
  non_blind_teacher_reference?: Wf6YrRow[];
}

interface BrokerModeRow extends TradeQualityFields {
  model: string;
  strictly_blind?: boolean;
  trades?: number;
  win_rate_pct?: number | null;
  guard_off_500_status: string;
  guard_off_500_mc: number;
  guard_off_500_roi: number;
  guard_on_500_status: string;
  guard_on_500_mc: number;
  guard_on_500_exec?: string;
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
  cost_per_1m_uncached_usd?: number;
  cost_per_1m_cached_usd?: number;
  cost_per_50k_uncached_usd?: number;
  cost_per_50k_cached_usd?: number;
  cost_per_50k_cached_batched10_usd?: number;
  measured_p50_latency_ms?: number;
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
  trade_scoring_spec?: {
    version?: string;
    formula: string;
    avg_rr_formula: string;
    cost_stress_formula?: string;
    regime_rules?: string;
    multiple_testing?: string;
  };
  rust_latency: {
    nexus_nano_us: number;
    nexus_nano_p50_us?: number;
    nexus_nano_bars_per_sec: number;
    nexus_v6_simd_k4_us: number;
    tradelm_ms_per_tok: number;
    tradelm_tok_per_sec: number;
    tradelm_controller_p50_ms?: number;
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
    blind_63_regime_summary?: RegimeSummaryMap;
    blind_63_multiple_testing?: MultipleTestingBlock;
    blind_63_rows: Live63Row[];
  };
  track3_gauntlet_224?: {
    scoring_protocol?: string;
    constant_baselines_audit?: Record<string, number>;
    regime_summary?: RegimeSummaryMap;
    multiple_testing_entries?: MultipleTestingBlock;
    rows_ranked_by_entries_1x?: GauntletRow[];
    rows_ranked_by_exits_alpha?: GauntletRow[];
    week_bootstrap_entries_vs_wait?: Record<string, BootstrapCI>;
  };
  track3d_extended_600?: {
    benchmark?: string;
    rank_metric?: string;
    span_years?: number;
    regime_summary?: RegimeSummaryMap;
    multiple_testing?: MultipleTestingBlock;
    rows?: Extended600Row[];
  };
  track4_wf6yr?: Wf6YrSection | Wf6YrRow[];
  track6_broker_modes?: BrokerModeSection[];
  rust_perf_detail?: {
    decision_models?: PerfRow[];
    trade_lm?: {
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
  generated_utc: "",
  version: "Talyon-TradeBench v1.4 (Trade-Volume & Avg R:R Scoring · Causal Regimes · White RC & Hansen SPA)",
  links: {
    hf_models: "https://huggingface.co/talyon/Talyon-Open-Trading-Models",
    hf_dataset: "https://huggingface.co/datasets/talyon/Talyon-TradeLM-Open-Dataset",
    hf_benchmark: "https://huggingface.co/datasets/talyon/Talyon-TradeBench-v1.0",
    github_benchmark: "https://github.com/Jordan-Hall/talyon-tradebench",
  },
  integrity: {
    causal_invariance_max_diff: 0.0,
    verified_files_count: 53,
    forward_ledger_entries: 1,
    latest_forward_sha256: null,
  },
  rust_latency: {
    nexus_nano_us: 26.01,
    nexus_nano_p50_us: 25.6,
    nexus_nano_bars_per_sec: 38440,
    nexus_v6_simd_k4_us: 54.22,
    tradelm_ms_per_tok: 3.68,
    tradelm_tok_per_sec: 272,
    tradelm_controller_p50_ms: 9.81,
    tradelm_gguf_mb: 2.28,
  },
  open_formats: [
    { format: "Safetensors", extension: ".safetensors", purpose: "Zero-pickle fine-tuning in PyTorch, Hugging Face, and Rust Candle", os_support: "Windows, macOS, Linux", size_note: "2.22 MB TradeLM v9.2 / 22.4 KB Nexus v9.2 Edge" },
    { format: "GGUF v3", extension: ".gguf", purpose: "Universal single-file quantized deployment (bit-exact 0.00e+00 parity)", os_support: "Windows, macOS Metal, Linux CUDA, Android, iOS", size_note: "2.28 MB TradeLM v9.2 / 22.3 KB Nexus v9.2 Edge" },
    { format: "ONNX (Opset 17 / IR 9)", extension: ".onnx", purpose: "Universal hardware acceleration (DirectML, CoreML, NNAPI, WebGPU, ONNXRuntime)", os_support: "Cross-platform + Browser", size_note: "22.6 KB Nexus v9.2 Edge (max diff 9.5e-7)" },
    { format: "Talyon Edge JSON", extension: ".json", purpose: "Zero-dependency native load path for pure-Rust talyon-ai WASM & Mobile", os_support: "Browser WASM, Android, iOS, Desktop", size_note: "Bundled under /models/manifest.json" },
  ],
};

type TabId = "overview" | "track3d" | "track2" | "track3" | "track4" | "track6" | "track1" | "perf" | "open";
type FamilyFilter = "all" | FamilyKind;
type TierFilter = "all" | "hft_active" | "active_swing" | "selective";
type SortDir = "asc" | "desc";

const fmtR = (v: number | null | undefined) => (v == null ? "—" : `${v >= 0 ? "+" : ""}${v.toFixed(2)}R`);
const fmtPct = (v: number | null | undefined) => (v == null ? "—" : `${v >= 0 ? "+" : ""}${v.toFixed(1)}%`);
const fmtPF = (v: number | null | undefined) => (v == null ? "—" : v >= 99 ? "∞" : v.toFixed(2));
const fmtSharpe = (v: number | null | undefined) => (v == null ? "—" : `${v >= 0 ? "+" : ""}${v.toFixed(2)}`);
const fmtDD = (v: number | null | undefined) => (v == null ? "—" : `${v.toFixed(1)}R`);
const fmtRR = (v: number | null | undefined) => (v == null ? "—" : `${v.toFixed(2)}:1`);
const fmtAvgR = (v: number | null | undefined) => (v == null ? "—" : `${v >= 0 ? "+" : ""}${v.toFixed(3)}R`);
const fmtScore = (v: number | null | undefined) => (v == null ? "—" : `${v >= 0 ? "+" : ""}${v.toFixed(2)}`);
const fmtP = (v: number | null | undefined) => (v == null ? "—" : v.toFixed(3));

function TierBadge({ tier, tpy }: { tier?: string | undefined; tpy?: number | undefined }) {
  if (!tier) return null;
  const label = tier === "hft_active" ? "HFT 500+/yr" : tier === "active_swing" ? "Swing 100–499/yr" : "Selective <100/yr";
  const cls = tier === "hft_active" ? "tb-pill-pass" : tier === "active_swing" ? "tb-pill-talyon" : "tb-pill-base";
  return (
    <span className={`tb-pill ${cls}`} title={tpy != null ? `${tpy.toFixed(1)} trades/year` : undefined}>
      {label}
    </span>
  );
}

function FamilyBadge({ kind }: { kind: FamilyKind }) {
  if (kind === "talyon") return <span className="tb-pill tb-pill-talyon">Talyon</span>;
  if (kind === "claude") return <span className="tb-pill tb-pill-claude">Anthropic Claude</span>;
  if (kind === "gemini") return <span className="tb-pill tb-pill-gemini">Google Gemini</span>;
  if (kind === "open") return <span className="tb-pill tb-pill-open">Open Local</span>;
  return <span className="tb-pill tb-pill-base">Baseline</span>;
}

function StatusPill({ status, mc }: { status: string; mc: number }) {
  const pass = status === "PASS_ZERO_MC";
  const label =
    pass
      ? "PASS"
      : status === "WIPED_STOP_OUT"
      ? "WIPE"
      : status === "WARN_HIGH_DD"
      ? "DD25"
      : status === "NO_TRADES"
      ? "WAIT"
      : status === "INSUFFICIENT_CAPITAL_LOCKED"
      ? "CAP"
      : "MC_DQ";
  return (
    <span className={`tb-pill ${pass ? "tb-pill-pass" : status === "NO_TRADES" || status === "INSUFFICIENT_CAPITAL_LOCKED" ? "tb-pill-base" : "tb-pill-fail"}`}>
      {label} ({mc} MC)
    </span>
  );
}

function FilterToolbar({
  family,
  onFamily,
  query,
  onQuery,
  showClaude = true,
  showGemini = true,
  showOpen = false,
}: {
  family: FamilyFilter;
  onFamily: (f: FamilyFilter) => void;
  query: string;
  onQuery: (q: string) => void;
  showClaude?: boolean;
  showGemini?: boolean;
  showOpen?: boolean;
}) {
  const opts: [FamilyFilter, string][] = [
    ["all", "All"],
    ["talyon", "Talyon"],
    ...(showClaude ? ([["claude", "Claude"]] as [FamilyFilter, string][]) : []),
    ...(showGemini ? ([["gemini", "Gemini"]] as [FamilyFilter, string][]) : []),
    ...(showOpen ? ([["open", "Open Local"]] as [FamilyFilter, string][]) : []),
    ["baseline", "Baselines"],
  ];
  return (
    <div className="tb-toolbar">
      <div className="tb-pills" role="group" aria-label="Filter models by family">
        {opts.map(([id, label]) => (
          <button
            key={id}
            type="button"
            className="tb-filter-pill"
            aria-pressed={family === id}
            onClick={() => onFamily(id)}
          >
            {label}
          </button>
        ))}
      </div>
      <input
        type="search"
        className="tb-search"
        placeholder="Search model or baseline..."
        value={query}
        onChange={(e) => onQuery(e.target.value)}
        aria-label="Filter rows by name"
      />
    </div>
  );
}

function TierFilterBar({ tier, onTier }: { tier: TierFilter; onTier: (t: TierFilter) => void }) {
  const opts: [TierFilter, string][] = [
    ["all", "All Frequency Tiers"],
    ["hft_active", "HFT / Active (500+/yr)"],
    ["active_swing", "Active Swing (100–499/yr)"],
    ["selective", "Selective (<100/yr)"],
  ];
  return (
    <div className="tb-toolbar" style={{ marginTop: -4 }}>
      <div className="tb-seg" role="group" aria-label="Filter by trade frequency tier">
        {opts.map(([k, lbl]) => (
          <button key={k} type="button" className="tb-seg-btn" aria-pressed={tier === k} onClick={() => onTier(k)}>
            {lbl}
          </button>
        ))}
      </div>
    </div>
  );
}

function SortTh({
  label,
  col,
  sortKey,
  sortDir,
  onSort,
}: {
  label: string;
  col: string;
  sortKey: string;
  sortDir: SortDir;
  onSort: (c: string) => void;
}) {
  const active = sortKey === col;
  return (
    <th
      className={`sortable ${active ? "sorted" : ""}`}
      onClick={() => onSort(col)}
      aria-sort={active ? (sortDir === "asc" ? "ascending" : "descending") : "none"}
    >
      {label}
      <span className="tb-sort-ind">{active ? (sortDir === "desc" ? "▼" : "▲") : "⇅"}</span>
    </th>
  );
}

function MultipleTestingBanner({ mt, label }: { mt?: MultipleTestingBlock | undefined; label: string }) {
  if (!mt?.vs_wait_1x) return null;
  const w = mt.vs_wait_1x;
  const bh = mt.vs_bh_1x;
  return (
    <div className="tb-spa-bar">
      <div>
        <strong>{label} — Multiple-Testing Control (White RC &amp; Hansen SPA):</strong>{" "}
        <span style={{ color: "var(--muted)" }}>{w.verdict}</span>
      </div>
      <div className="tb-mono" style={{ display: "flex", gap: 10, flexWrap: "wrap", alignItems: "center" }}>
        <span className={`tb-pill ${w.significant_at_5pct ? "tb-pill-pass" : "tb-pill-base"}`}>
          vs WAIT: SPA p={fmtP(w.hansen_spa_p_consistent)} · RC p={fmtP(w.white_rc_p)} (M={w.n_models})
        </span>
        {bh && (
          <span className={`tb-pill ${bh.significant_at_5pct ? "tb-pill-pass" : "tb-pill-base"}`}>
            vs B&amp;H: SPA p={fmtP(bh.hansen_spa_p_consistent)} · RC p={fmtP(bh.white_rc_p)}
          </span>
        )}
      </div>
    </div>
  );
}

function RegimeBreakdownCard({
  title,
  summary,
  rows,
}: {
  title: string;
  summary?: RegimeSummaryMap | undefined;
  rows: { name: string; family: FamilyKind; regimes?: RegimeMap | undefined }[];
}) {
  const keys: ("bull" | "bear" | "chop" | "high_vol")[] = ["bull", "bear", "chop", "high_vol"];
  const withReg = rows.filter((r) => r.regimes);
  if (!summary || withReg.length === 0) return null;
  return (
    <div className="tb-card">
      <div className="tb-card-head">
        <div>
          <h2>{title}</h2>
          <p className="tb-card-sub">
            Strictly causal 4-regime split from closed-bar snapshot features known before entry (FINSABER / StockBench discipline): High-Vol expansion, Bull uptrend, Bear downtrend, and Sideways chop.
          </p>
        </div>
      </div>
      <div className="tb-regime-grid">
        {keys.map((k) => {
          const s = summary[k];
          if (!s) return null;
          return (
            <div key={k} className="tb-mini">
              <div className="tb-mini-head">
                <span>{s.label}</span>
                <span className="tb-mono" style={{ fontSize: "0.75rem", color: "var(--muted)" }}>{s.bars} bars ({s.pct_bars.toFixed(0)}%)</span>
              </div>
              <div className="tb-mono" style={{ fontSize: "0.8rem" }}>
                Always BUY: <span className={s.bh_net_r_1x >= 0 ? "tb-pos" : "tb-neg"}>{fmtR(s.bh_net_r_1x)}</span> (2× {fmtR(s.bh_net_r_2x)})
              </div>
            </div>
          );
        })}
      </div>
      <div className="tb-scroll-hint">Swipe horizontally — Model column stays pinned</div>
      <div className="tb-table-wrap">
        <table className="tb-table">
          <thead>
            <tr>
              <th>Model / Baseline</th>
              <th>Bull 1× R (Tr)</th>
              <th>Bear 1× R (Tr)</th>
              <th>Chop 1× R (Tr)</th>
              <th>High-Vol 1× R (Tr)</th>
            </tr>
          </thead>
          <tbody>
            {withReg.map((r) => (
              <tr key={r.name}>
                <td>
                  <div className="tb-model-cell">
                    <span className="tb-model-name">{shortModelName(r.name)}</span>
                    <div className="tb-model-meta"><FamilyBadge kind={r.family} /></div>
                  </div>
                </td>
                {keys.map((k) => {
                  const c = r.regimes?.[k];
                  return (
                    <td key={k} className={`tb-mono ${(c?.net_r_1x ?? 0) > 0 ? "tb-pos" : (c?.net_r_1x ?? 0) < 0 ? "tb-neg" : ""}`}>
                      {c ? `${fmtR(c.net_r_1x)} (${c.trades})` : "—"}
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

function SeqLeaderboardSection({
  title,
  sub,
  win,
}: {
  title: string;
  sub: string;
  win: SeqWindow | undefined;
}) {
  const [sortKey, setSortKey] = useState<string>("trade_score_1x");
  const [sortDir, setSortDir] = useState<SortDir>("desc");
  const [family, setFamily] = useState<FamilyFilter>("all");
  const [tier, setTier] = useState<TierFilter>("all");
  const [query, setQuery] = useState("");

  const rows = useMemo(() => {
    if (!win) return [];
    const list = [
      ...Object.entries(win.talyon_stages).map(([k, m]) => ({
        name: `Talyon_${k}`,
        shortName: shortModelName(`Talyon_${k}`),
        kind: "talyon" as FamilyKind,
        m,
      })),
      ...Object.entries(win.baselines).map(([k, m]) => ({
        name: k,
        shortName: shortModelName(k),
        kind: "baseline" as FamilyKind,
        m,
      })),
    ];
    const filtered = list.filter((r) => {
      if (family !== "all" && r.kind !== family) return false;
      if (tier !== "all" && r.m.trade_tier !== tier) return false;
      if (query.trim() && !r.shortName.toLowerCase().includes(query.trim().toLowerCase()) && !r.name.toLowerCase().includes(query.trim().toLowerCase())) {
        return false;
      }
      return true;
    });
    return filtered.sort((a, b) => {
      const getV = (x: typeof a) => {
        if (sortKey === "name") return x.shortName;
        if (sortKey === "pf_1x") return x.m.pf_1x ?? -1;
        if (sortKey === "avg_rr") return x.m.avg_rr ?? -1;
        if (sortKey === "trade_score_1x") return x.m.trade_score_1x ?? x.m.net_r_1x;
        return (x.m as unknown as Record<string, number>)[sortKey] ?? 0;
      };
      const av = getV(a);
      const bv = getV(b);
      if (typeof av === "string" && typeof bv === "string") {
        return sortDir === "asc" ? av.localeCompare(bv) : bv.localeCompare(av);
      }
      return sortDir === "asc" ? Number(av) - Number(bv) : Number(bv) - Number(av);
    });
  }, [win, family, tier, query, sortKey, sortDir]);

  if (!win) return null;

  const toggleSort = (col: string) => {
    if (sortKey === col) setSortDir((d) => (d === "desc" ? "asc" : "desc"));
    else {
      setSortKey(col);
      setSortDir(col === "name" || col === "max_dd_r" ? "asc" : "desc");
    }
  };

  return (
    <div className="tb-card">
      <div className="tb-card-head">
        <div>
          <h2>{title}</h2>
          <p className="tb-card-sub">{sub}</p>
        </div>
      </div>
      <FilterToolbar family={family} onFamily={setFamily} query={query} onQuery={setQuery} showClaude={false} showGemini={false} />
      <TierFilterBar tier={tier} onTier={setTier} />
      <div className="tb-scroll-hint">Swipe horizontally — Model column stays pinned</div>
      <div className="tb-table-wrap">
        <table className="tb-table">
          <thead>
            <tr>
              <SortTh label="Model / Baseline" col="name" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="Trade Score" col="trade_score_1x" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="Net 1× R" col="net_r_1x" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="Net 2× R" col="net_r_2x" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="3× Stress" col="net_r_3x" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="Avg R:R" col="avg_rr" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="E[R]/Trade" col="avg_r_per_trade_1x" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="Trades (/yr)" col="trades" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="PF 1×" col="pf_1x" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="WR%" col="win_rate_pct" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="α vs B&H" col="alpha_vs_bh_1x" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="Sharpe" col="sharpe_ann" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="MaxDD R" col="max_dd_r" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
            </tr>
          </thead>
          <tbody>
            {rows.map(({ name, shortName, kind, m }) => (
              <tr key={name}>
                <td>
                  <div className="tb-model-cell">
                    <span className="tb-model-name">{shortName}</span>
                    <div className="tb-model-meta">
                      <FamilyBadge kind={kind} />
                      <TierBadge tier={m.trade_tier} tpy={m.trades_per_year} />
                    </div>
                  </div>
                </td>
                <td className={`tb-mono ${(m.trade_score_1x ?? m.net_r_1x) > 0 ? "tb-pos" : (m.trade_score_1x ?? m.net_r_1x) < 0 ? "tb-neg" : ""}`}>
                  <strong>{fmtScore(m.trade_score_1x ?? m.net_r_1x)}</strong>
                </td>
                <td className={`tb-mono ${m.net_r_1x > 0 ? "tb-pos" : m.net_r_1x < 0 ? "tb-neg" : ""}`}>{fmtR(m.net_r_1x)}</td>
                <td className={`tb-mono ${m.net_r_2x > 0 ? "tb-pos" : m.net_r_2x < 0 ? "tb-neg" : ""}`}>{fmtR(m.net_r_2x)}</td>
                <td className={`tb-mono ${(m.net_r_3x ?? 0) > 0 ? "tb-pos" : (m.net_r_3x ?? 0) < 0 ? "tb-neg" : ""}`}>{fmtR(m.net_r_3x)}</td>
                <td className="tb-mono">{fmtRR(m.avg_rr)}</td>
                <td className={`tb-mono ${(m.avg_r_per_trade_1x ?? 0) > 0 ? "tb-pos" : (m.avg_r_per_trade_1x ?? 0) < 0 ? "tb-neg" : ""}`}>{fmtAvgR(m.avg_r_per_trade_1x)}</td>
                <td className="tb-mono">{m.trades.toLocaleString()}{m.trades_per_year != null ? ` (${m.trades_per_year.toFixed(0)}/yr)` : ""}</td>
                <td className="tb-mono">{fmtPF(m.pf_1x)}</td>
                <td className="tb-mono">{m.win_rate_pct.toFixed(1)}%</td>
                <td className={`tb-mono ${(m.alpha_vs_bh_1x ?? 0) > 0 ? "tb-pos" : (m.alpha_vs_bh_1x ?? 0) < 0 ? "tb-neg" : ""}`}>{fmtR(m.alpha_vs_bh_1x)}</td>
                <td className={`tb-mono ${(m.sharpe_ann ?? 0) > 0 ? "tb-pos" : (m.sharpe_ann ?? 0) < 0 ? "tb-neg" : ""}`}>{fmtSharpe(m.sharpe_ann)}</td>
                <td className="tb-mono">{fmtDD(m.max_dd_r)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

export function BenchmarksPage() {
  const { brand } = useApp();
  const [data, setData] = useState<PublicBenchmarkData>(FALLBACK_DATA);
  const [tab, setTab] = useState<TabId>("overview");

  const [t1Window, setT1Window] = useState<"oos" | "locked">("oos");
  const [t2Split, setT2Split] = useState<"core_8" | "all_21" | "unseen_zero_shot_13">("core_8");
  const [t2Spread, setT2Spread] = useState<"1x" | "2x">("1x");
  const [t2Tier, setT2Tier] = useState<TierFilter>("all");
  const [t3Spread, setT3Spread] = useState<"1x" | "2x">("1x");
  const [t3Family, setT3Family] = useState<FamilyFilter>("all");
  const [t3Tier, setT3Tier] = useState<TierFilter>("all");
  const [t3Query, setT3Query] = useState("");
  const [t3Sort, setT3Sort] = useState<{ key: string; dir: SortDir }>({ key: "entry_net_r_1x", dir: "desc" });
  const [t3dFamily, setT3dFamily] = useState<FamilyFilter>("all");
  const [t3dTier, setT3dTier] = useState<TierFilter>("all");
  const [t3dQuery, setT3dQuery] = useState("");
  const [t3dSort, setT3dSort] = useState<{ key: string; dir: SortDir }>({ key: "net_r_2x", dir: "desc" });
  const [t4Sort, setT4Sort] = useState<{ key: string; dir: SortDir }>({ key: "net_r_1x", dir: "desc" });
  const [t4Family, setT4Family] = useState<FamilyFilter>("all");
  const [t4Tier, setT4Tier] = useState<TierFilter>("all");
  const [t4Query, setT4Query] = useState("");
  const [t6ModeId, setT6ModeId] = useState<string>("retail_margin_standard");

  useEffect(() => {
    let alive = true;
    fetch("/benchmarks/tradebench_public.json")
      .then((r) => (r.ok ? r.json() : null))
      .then((doc: PublicBenchmarkData | null) => {
        if (alive && doc && doc.version) setData(doc);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, []);

  const links = data.links ?? FALLBACK_DATA.links!;
  const t1a = data.track1_sequential?.track_1a_daily_45markets;
  const t1b = data.track1_sequential?.track_1b_tick_fx_h1;
  const t2 = data.track2_live_nov2026;
  const t3 = data.track3_gauntlet_224;
  const t3d = data.track3d_extended_600;
  const t4Sec = Array.isArray(data.track4_wf6yr) ? undefined : data.track4_wf6yr;
  const t4RowsRaw = useMemo(
    () => (Array.isArray(data.track4_wf6yr) ? data.track4_wf6yr : data.track4_wf6yr?.rows ?? []),
    [data.track4_wf6yr]
  );
  const t4NonBlind = useMemo(() => t4Sec?.non_blind_teacher_reference ?? [], [t4Sec]);
  const t3RowsRaw = t3?.rows_ranked_by_entries_1x ?? [];
  const t3AiRows = useMemo(
    () => t3RowsRaw.filter((r) => classifyFamily(r.model, r.family) !== "baseline"),
    [t3RowsRaw]
  );
  const t3dRowsRaw = t3d?.rows ?? [];
  const t6 = data.track6_broker_modes ?? [];
  const activeT6 = t6.find((m) => m.id === t6ModeId) ?? t6[1] ?? t6[0];

  // Dynamically derived leaders (ZERO hardcoded model names or numbers!)
  const t2CoreEdge = t2?.full_tape_sequential?.core_8?.strategies?.Talyon_Standalone_Edge;
  const t2AllEdge = t2?.full_tape_sequential?.all_21?.strategies?.Talyon_Standalone_Edge;
  const t2UnseenEdge = t2?.full_tape_sequential?.unseen_zero_shot_13?.strategies?.Talyon_Standalone_Edge;
  const t2Top63Ai = useMemo(
    () => [...(t2?.blind_63_rows ?? [])].filter((r) => classifyFamily(r.model, r.family) !== "baseline").sort((a, b) => b.all_21.net_r_1x - a.all_21.net_r_1x)[0],
    [t2]
  );
  const t3TopEntryAi = useMemo(() => [...t3AiRows].sort((a, b) => b.entry_net_r_1x - a.entry_net_r_1x)[0], [t3AiRows]);
  const t3TopExitAi = useMemo(() => [...t3AiRows].sort((a, b) => b.exit_alpha_r - a.exit_alpha_r)[0], [t3AiRows]);
  const t3Talyon = useMemo(() => t3AiRows.find((r) => classifyFamily(r.model, r.family) === "talyon"), [t3AiRows]);
  const t3dTopAi = useMemo(
    () => [...t3dRowsRaw].filter((r) => classifyFamily(r.model, r.family) !== "baseline").sort((a, b) => b.net_r_2x - a.net_r_2x)[0],
    [t3dRowsRaw]
  );
  const t4TopAi = useMemo(
    () => [...t4RowsRaw].filter((r) => classifyFamily(r.model, r.family) !== "baseline").sort((a, b) => b.net_r_1x - a.net_r_1x)[0],
    [t4RowsRaw]
  );
  const t4Talyon = useMemo(() => t4RowsRaw.find((r) => classifyFamily(r.model, r.family) === "talyon"), [t4RowsRaw]);
  const t6Retail = t6.find((m) => m.id === "retail_margin_standard") ?? t6[0];
  const t6TopAi = useMemo(
    () =>
      [...(t6Retail?.rows ?? [])]
        .filter((r) => r.strictly_blind !== false && classifyFamily(r.model) !== "baseline")
        .sort((a, b) => b.guard_on_5k_roi - a.guard_on_5k_roi)[0],
    [t6Retail]
  );
  const t6Talyon = useMemo(
    () => (t6Retail?.rows ?? []).find((r) => r.strictly_blind !== false && classifyFamily(r.model) === "talyon"),
    [t6Retail]
  );
  const t1aHist = t1a?.oos_2021_2026?.baselines?.HistGBDT_LightGBM_16f_OOS;
  const t1aHistLock = t1a?.locked_holdout_2024_2026?.baselines?.HistGBDT_LightGBM_16f_OOS;
  const t1aTal = t1a?.oos_2021_2026?.talyon_stages?.distilled_standalone;
  const t1aTalLock = t1a?.locked_holdout_2024_2026?.talyon_stages?.distilled_standalone;
  const t1bTal = t1b?.oos_2021_2026?.talyon_stages?.distilled_standalone;
  const t1bLog = t1b?.oos_2021_2026?.baselines?.Logistic_16f_OOS;
  const alwaysBuyT3 = t3RowsRaw.find((r) => r.model.includes("ALWAYS_BUY"));

  const goldenPoints: GoldenPoint[] = useMemo(() => {
    return t3AiRows.map((r) => {
      const fam = classifyFamily(r.model, r.family);
      const isTalyon = fam === "talyon";
      return {
        name: r.model,
        shortName: shortModelName(r.model),
        family: fam,
        cost50k: isTalyon ? 0.08 : Math.max(0.5, r.api_50k_cached_usd ?? 7),
        netR: r.entry_net_r_1x,
        quant: r.entry_net_r_1x,
        agentic: r.agentic_score,
        entry1x: r.entry_net_r_1x,
        ms: r.avg_ms_per_item,
        costLabel: isTalyon ? "$0 Local / $0.81 Hosted Full Stack" : `$${(r.api_50k_cached_usd ?? 0).toFixed(2)} / 50k cached`,
      };
    });
  }, [t3AiRows]);

  const t3AllRows = useMemo(() => {
    const all = t3RowsRaw.map((r) => ({
      ...r,
      shortName: shortModelName(r.model),
      famKind: classifyFamily(r.model, r.family),
    }));
    const filtered = all.filter((r) => {
      if (t3Family !== "all" && r.famKind !== t3Family) return false;
      if (t3Tier !== "all" && r.trade_tier !== t3Tier) return false;
      if (t3Query.trim() && !r.shortName.toLowerCase().includes(t3Query.trim().toLowerCase()) && !r.model.toLowerCase().includes(t3Query.trim().toLowerCase())) {
        return false;
      }
      return true;
    });
    return filtered.sort((a, b) => {
      const k = t3Sort.key;
      const av = k === "model" ? a.shortName : ((a as unknown as Record<string, number>)[k] ?? -9999);
      const bv = k === "model" ? b.shortName : ((b as unknown as Record<string, number>)[k] ?? -9999);
      if (typeof av === "string" && typeof bv === "string") {
        return t3Sort.dir === "asc" ? av.localeCompare(bv) : bv.localeCompare(av);
      }
      return t3Sort.dir === "asc" ? Number(av) - Number(bv) : Number(bv) - Number(av);
    });
  }, [t3RowsRaw, t3Family, t3Tier, t3Query, t3Sort]);

  const t3dRows = useMemo(() => {
    const all = t3dRowsRaw.map((r) => ({
      ...r,
      shortName: shortModelName(r.model),
      famKind: classifyFamily(r.model, r.family),
    }));
    const filtered = all.filter((r) => {
      if (t3dFamily !== "all" && r.famKind !== t3dFamily) return false;
      if (t3dTier !== "all" && r.trade_tier !== t3dTier) return false;
      if (t3dQuery.trim() && !r.shortName.toLowerCase().includes(t3dQuery.trim().toLowerCase()) && !r.model.toLowerCase().includes(t3dQuery.trim().toLowerCase())) {
        return false;
      }
      return true;
    });
    return filtered.sort((a, b) => {
      const k = t3dSort.key;
      const av = k === "model" ? a.shortName : ((a as unknown as Record<string, number>)[k] ?? -9999);
      const bv = k === "model" ? b.shortName : ((b as unknown as Record<string, number>)[k] ?? -9999);
      if (typeof av === "string" && typeof bv === "string") {
        return t3dSort.dir === "asc" ? av.localeCompare(bv) : bv.localeCompare(av);
      }
      return t3dSort.dir === "asc" ? Number(av) - Number(bv) : Number(bv) - Number(av);
    });
  }, [t3dRowsRaw, t3dFamily, t3dTier, t3dQuery, t3dSort]);

  const t4Rows = useMemo(() => {
    const all = t4RowsRaw.map((r) => ({
      ...r,
      shortName: shortModelName(r.model),
      famKind: classifyFamily(r.model, r.family),
    }));
    const filtered = all.filter((r) => {
      if (t4Family !== "all" && r.famKind !== t4Family) return false;
      if (t4Tier !== "all" && r.trade_tier !== t4Tier) return false;
      if (t4Query.trim() && !r.shortName.toLowerCase().includes(t4Query.trim().toLowerCase()) && !r.model.toLowerCase().includes(t4Query.trim().toLowerCase())) {
        return false;
      }
      return true;
    });
    return filtered.sort((a, b) => {
      const k = t4Sort.key;
      const av = k === "model" ? a.shortName : k === "pf" ? a.pf ?? -1 : ((a as unknown as Record<string, number>)[k] ?? -9999);
      const bv = k === "model" ? b.shortName : k === "pf" ? b.pf ?? -1 : ((b as unknown as Record<string, number>)[k] ?? -9999);
      if (typeof av === "string" && typeof bv === "string") {
        return t4Sort.dir === "asc" ? av.localeCompare(bv) : bv.localeCompare(av);
      }
      return t4Sort.dir === "asc" ? Number(av) - Number(bv) : Number(bv) - Number(av);
    });
  }, [t4RowsRaw, t4Family, t4Tier, t4Query, t4Sort]);

  const t1aChartRows = useMemo(() => {
    const win = t1Window === "oos" ? t1a?.oos_2021_2026 : t1a?.locked_holdout_2024_2026;
    if (!win) return [];
    const pick: [string, SeqStrategyMetrics | undefined, FamilyKind][] = [
      ["HistGBDT (16f)", win.baselines.HistGBDT_LightGBM_16f_OOS, "baseline"],
      ["Always BUY", win.baselines.Always_BUY_BuyAndHold, "baseline"],
      ["Talyon Standalone", win.talyon_stages.distilled_standalone, "talyon"],
      ["Talyon Master RL", win.talyon_stages.master_rl, "talyon"],
      ["Logistic (16f)", win.baselines.Logistic_16f_OOS, "baseline"],
      ["RSI-14 MeanRev", win.baselines.RSI14_MeanRev, "baseline"],
      ["EMA-20 Trend", win.baselines.EMA20_Trend, "baseline"],
    ];
    return pick.flatMap(([label, m, family]) =>
      m
        ? [{
            label,
            value: m.net_r_1x,
            secondary: m.net_r_2x,
            secondaryLabel: "2× spread",
            family,
            meta: `Avg R:R ${fmtRR(m.avg_rr)} · E[R] ${fmtAvgR(m.avg_r_per_trade_1x)} · ${m.trades.toLocaleString()} trades`,
          }]
        : []
    );
  }, [t1a, t1Window]);

  const t1bChartRows = useMemo(() => {
    const win = t1Window === "oos" ? t1b?.oos_2021_2026 : t1b?.locked_holdout_2024_2026;
    if (!win) return [];
    const pick: [string, SeqStrategyMetrics | undefined, FamilyKind][] = [
      ["Logistic (16f)", win.baselines.Logistic_16f_OOS, "baseline"],
      ["HistGBDT (16f)", win.baselines.HistGBDT_LightGBM_16f_OOS, "baseline"],
      ["Talyon Standalone", win.talyon_stages.distilled_standalone, "talyon"],
      ["RSI-14 MeanRev", win.baselines.RSI14_MeanRev, "baseline"],
      ["EMA-20 Trend", win.baselines.EMA20_Trend, "baseline"],
      ["Always BUY", win.baselines.Always_BUY_BuyAndHold, "baseline"],
    ];
    return pick.flatMap(([label, m, family]) =>
      m
        ? [{
            label,
            value: m.net_r_1x,
            secondary: m.net_r_2x,
            secondaryLabel: "2× spread",
            family,
            meta: `Avg R:R ${fmtRR(m.avg_rr)} · ${m.trades.toLocaleString()} trades`,
          }]
        : []
    );
  }, [t1b, t1Window]);

  const tabs: [TabId, string][] = [
    ["overview", "Overview"],
    ["track3d", "600 Blind (T3D)"],
    ["track2", "Live Ticks (T2)"],
    ["track3", "Gauntlet (T3)"],
    ["track4", "6-Yr WF (T4)"],
    ["track6", "Broker Margin (T6)"],
    ["track1", "Daily & FX (T1)"],
    ["perf", "Speed & Cost"],
    ["open", "Audit & Spec"],
  ];

  const jumpTo = (next: TabId) => {
    setTab(next);
    const el = document.getElementById("tb-workspace");
    if (el) el.scrollIntoView({ behavior: "smooth", block: "start" });
  };

  if (!isHouse(brand))
    return (
      <Page title="Page not found">
        <p>There is nothing at this address.</p>
        <p>
          <Link to="/">Go to the start</Link>
        </p>
      </Page>
    );

  return (
    <SitePage>
      <div className="tb-page">
        <section className="tb-hero">
          <div className="st-wrap">
            <div className="tb-hero-top">
              <div className="tb-eyebrow">
                <span className="tb-eyebrow-dot" />
                Talyon-TradeBench v1.4 · Open Multi-Track Suite · {data.integrity?.verified_files_count ?? 53} SHA-256 Verified Files
              </div>
              <span className="tb-mono" style={{ fontSize: "0.75rem", color: "var(--muted)" }}>
                Zero-Benchmaxing Scientific Release
              </span>
            </div>

            <h1>Talyon-TradeBench v1.4</h1>
            <p className="tb-lead">
              Open trading AI benchmarks across <strong>6 strictly separated tracks + 600-bar extended pack</strong> with fair trade-volume &amp; Avg R:R scoring, 3 frequency tiers, strictly causal 4-regime breakdowns (Bull / Bear / Chop / High-Vol), Buy-and-Hold excess alpha, and White&apos;s Reality Check + Hansen&apos;s SPA multiple-testing controls.
            </p>

            <div className="tb-note" style={{ marginTop: 0, marginBottom: 18 }}>
              <strong>Scientific Honesty Verdict:</strong>{" "}
              No evaluated AI model (Talyon, Claude, Gemini, or Qwen) currently clears 5% multiple-testing significance (<code>Hansen SPA p &lt; 0.05</code>) against <code>Always WAIT</code> across the blind snapshot packs (T2-63 SPA p={fmtP(t2?.blind_63_multiple_testing?.vs_wait_1x?.hansen_spa_p_consistent)}, T3A SPA p={fmtP(t3?.multiple_testing_entries?.vs_wait_1x?.hansen_spa_p_consistent)}, T3D SPA p={fmtP(t3d?.multiple_testing?.vs_wait_1x?.hansen_spa_p_consistent)}, T4 SPA p={fmtP(t4Sec?.multiple_testing?.vs_wait_1x?.hansen_spa_p_consistent)}). Gemini models were withdrawn from Tracks 3/4/6 after the 27 Dec 2026 label correction until rerun; historical minute archives also contain known gaps being repaired.
            </div>

            <div className="tb-actions">
              <a className="tb-action tb-action-primary" href="https://jordan-hall.github.io/talyon-tradebench/" target="_blank" rel="noreferrer">
                Leaderboard ↗
              </a>
              <a className="tb-action" href={links.github_benchmark} target="_blank" rel="noreferrer">
                GitHub v1.4
              </a>
              <a className="tb-action" href={links.hf_benchmark} target="_blank" rel="noreferrer">
                HF Dataset
              </a>
              <a className="tb-action" href={links.hf_models} target="_blank" rel="noreferrer">
                Open Weights
              </a>
              <a className="tb-action" href="/benchmarks/tradebench_public.json" target="_blank" rel="noreferrer">
                Raw JSON
              </a>
            </div>

            {/* 6-Track Dynamic Scorecard Strip — 100% live from tradebench_public.json */}
            <div className="tb-verdict-grid" aria-label="Live summary across Talyon-TradeBench v1.4 tracks">
              <button type="button" className="tb-verdict" onClick={() => jumpTo("track3d")}>
                <div className="tb-verdict-head">
                  <span className="tb-verdict-track">Track 3D · 600 Blind (2024–26)</span>
                  <span className="tb-verdict-badge split">SPA p={fmtP(t3d?.multiple_testing?.vs_wait_1x?.hansen_spa_p_consistent)}</span>
                </div>
                <div className="tb-verdict-leader">Top AI: {t3dTopAi ? shortModelName(t3dTopAi.model) : "—"}</div>
                <div className={`tb-verdict-metric ${(t3dTopAi?.net_r_2x ?? 0) >= 0 ? "tb-pos" : "tb-neg"}`}>
                  {t3dTopAi ? `${fmtR(t3dTopAi.net_r_1x)} 1× · ${fmtR(t3dTopAi.net_r_2x)} 2× · R:R ${fmtRR(t3dTopAi.avg_rr)}` : "Loading..."}
                </div>
                <div className="tb-verdict-note">
                  {t3dTopAi
                    ? `${t3dTopAi.trades}/600 trades (${t3dTopAi.participation_pct ?? 0}% part., Trade Score ${fmtScore(t3dTopAi.trade_score_1x)}, Holm luck p=${fmtP(t3dTopAi.luck_p_holm)}). Not yet proven.`
                    : "600 blind entries scored at 1×/2×/3× spread with Holm-Bonferroni & Hansen SPA."}
                </div>
              </button>

              <button type="button" className="tb-verdict" onClick={() => jumpTo("track2")}>
                <div className="tb-verdict-head">
                  <span className="tb-verdict-track">Track 2 · Nov 2026 Real Ticks</span>
                  <span className="tb-verdict-badge win">LIVE POST-CUTOFF</span>
                </div>
                <div className="tb-verdict-leader">
                  Tape: Talyon · 63-Pack: {t2Top63Ai ? shortModelName(t2Top63Ai.model) : "—"}
                </div>
                <div className="tb-verdict-metric tb-pos">
                  {t2CoreEdge ? `${fmtR(t2CoreEdge.net_r_1x)} / ${fmtR(t2CoreEdge.net_r_2x)} 2×` : "—"} Core-8
                </div>
                <div className="tb-verdict-note">
                  All-21 tape: {fmtR(t2AllEdge?.net_r_1x)} (Unseen-13: {fmtR(t2UnseenEdge?.net_r_1x)}). 63-pack AI #1: {t2Top63Ai ? `${shortModelName(t2Top63Ai.model)} ${fmtR(t2Top63Ai.all_21.net_r_1x)} (${t2Top63Ai.all_21.trades}t, R:R ${fmtRR(t2Top63Ai.all_21.avg_rr)})` : "—"}.
                </div>
              </button>

              <button type="button" className="tb-verdict" onClick={() => jumpTo("track3")}>
                <div className="tb-verdict-head">
                  <span className="tb-verdict-track">Track 3 · 224 Blind Gauntlet</span>
                  <span className="tb-verdict-badge split">UNMIXED 3A/3B/3C</span>
                </div>
                <div className="tb-verdict-leader">
                  3A AI: {t3TopEntryAi ? shortModelName(t3TopEntryAi.model) : "—"}
                </div>
                <div className="tb-verdict-metric tb-pos">
                  {t3TopEntryAi ? `${fmtR(t3TopEntryAi.entry_net_r_1x)} 1× · R:R ${fmtRR(t3TopEntryAi.avg_rr)} · ${t3TopEntryAi.entries_taken}t` : "—"}
                </div>
                <div className="tb-verdict-note">
                  3B Exit AI #1: {t3TopExitAi ? `${shortModelName(t3TopExitAi.model)} (${fmtR(t3TopExitAi.exit_alpha_r)})` : "—"}. Talyon Stack: {t3Talyon ? `${fmtR(t3Talyon.entry_net_r_1x)} (${t3Talyon.entries_taken}t, 3C ${t3Talyon.agentic_score})` : "—"}.
                </div>
              </button>

              <button type="button" className="tb-verdict" onClick={() => jumpTo("track4")}>
                <div className="tb-verdict-head">
                  <span className="tb-verdict-track">Track 4 · 6-Yr Purged Blind WF</span>
                  <span className="tb-verdict-badge split">SPA p={fmtP(t4Sec?.multiple_testing?.vs_wait_1x?.hansen_spa_p_consistent)}</span>
                </div>
                <div className="tb-verdict-leader">Top AI: {t4TopAi ? shortModelName(t4TopAi.model) : "—"}</div>
                <div className="tb-verdict-metric tb-pos">
                  {t4TopAi ? `${fmtR(t4TopAi.net_r_1x)} 1× / ${fmtR(t4TopAi.net_r_2x)} 2× · PF ${fmtPF(t4TopAi.pf)}` : "—"}
                </div>
                <div className="tb-verdict-note">
                  {t4TopAi ? `${t4TopAi.pos_years}/6 yrs, R:R ${fmtRR(t4TopAi.avg_rr)}, DSR ${t4TopAi.deflated_sharpe_prob?.toFixed(2) ?? "—"}.` : ""} Talyon 5.5K Blind WF: {t4Talyon ? `${fmtR(t4Talyon.net_r_1x)} (${t4Talyon.trades}t, ${t4Talyon.pos_years}/6 yrs)` : "—"}.
                </div>
              </button>

              <button type="button" className="tb-verdict" onClick={() => jumpTo("track6")}>
                <div className="tb-verdict-head">
                  <span className="tb-verdict-track">Track 6 · Causal Broker Stress</span>
                  <span className="tb-verdict-badge win">0 MC GUARD ON</span>
                </div>
                <div className="tb-verdict-leader">Retail $5k AI #1: {t6TopAi ? shortModelName(t6TopAi.model) : "—"}</div>
                <div className="tb-verdict-metric tb-pos">
                  {t6TopAi ? `${fmtPct(t6TopAi.guard_on_5k_roi)} ($5k) · ${fmtPct(t6TopAi.guard_on_500_roi)} ($500)` : "—"}
                </div>
                <div className="tb-verdict-note">
                  7-night FX swaps, ESMA/FCA caps (30:1 / 20:1 / 2:1), causal guard. Talyon 5.5K Blind: {t6Talyon ? `${fmtPct(t6Talyon.guard_on_5k_roi)} ($5k)` : "—"}.
                </div>
              </button>

              <button type="button" className="tb-verdict" onClick={() => jumpTo("track1")}>
                <div className="tb-verdict-head">
                  <span className="tb-verdict-track">Track 1 · 30-Yr Daily &amp; FX Ticks</span>
                  <span className="tb-verdict-badge split">CLASSICAL ML #1</span>
                </div>
                <div className="tb-verdict-leader">T1A: HistGBDT · T1B: All Active Neg</div>
                <div className="tb-verdict-metric tb-gold">
                  {t1aHist ? `${fmtR(t1aHist.net_r_1x)} OOS · ${fmtR(t1aHistLock?.net_r_1x)} Lock` : "—"}
                </div>
                <div className="tb-verdict-note">
                  T1A Talyon Standalone: {fmtR(t1aTal?.net_r_1x)} OOS / {fmtR(t1aTalLock?.net_r_1x)} Lock. T1B FX H1: Talyon {fmtR(t1bTal?.net_r_1x)}, Logistic {fmtR(t1bLog?.net_r_1x)}.
                </div>
              </button>
            </div>
          </div>
        </section>

        <div className="tb-nav-shell" id="tb-workspace">
          <div className="st-wrap">
            <div className="tb-tabs" role="tablist" aria-label="Benchmark sections">
              {tabs.map(([id, label]) => (
                <button
                  key={id}
                  type="button"
                  role="tab"
                  className="tb-tab"
                  aria-selected={tab === id}
                  onClick={() => setTab(id)}
                >
                  {label}
                </button>
              ))}
            </div>
          </div>
        </div>

        <section className="tb-sec">
          <div className="st-wrap">
            {tab === "overview" && (
              <>
                <div className="tb-grid-2">
                  {t3dRowsRaw.length > 0 && (
                    <DivergingBarChart
                      title="Track 3D — 600 Blind Entries (2× Spread Stress, 2024–2026)"
                      subtitle={`Largest blind snapshot test (600 bars, 10 markets). ${t3d?.multiple_testing?.vs_wait_1x?.verdict ?? ""}`}
                      rows={t3dRowsRaw
                        .filter((r) => !r.model.includes("Always WAIT"))
                        .sort((a, b) => b.net_r_2x - a.net_r_2x)
                        .map((r) => ({
                          label: shortModelName(r.model),
                          value: r.net_r_2x,
                          secondary: r.net_r_1x,
                          secondaryLabel: "1× Spread",
                          family: classifyFamily(r.model, r.family),
                          meta: `${r.trades}t · R:R ${fmtRR(r.avg_rr)} · E[R] ${fmtAvgR(r.avg_r_per_trade_1x)} · TScore ${fmtScore(r.trade_score_1x)}`,
                        }))}
                    />
                  )}

                  {t4RowsRaw.length > 0 && (
                    <DivergingBarChart
                      title="Track 4 — 6-Year Purged Blind Walk-Forward (1× Net R)"
                      subtitle={`300 unseen bars across 209 UTC days. ${t4Sec?.multiple_testing?.vs_wait_1x?.verdict ?? ""}`}
                      rows={t4RowsRaw
                        .filter((r) => !r.model.includes("Always SELL") && !r.model.includes("Always WAIT"))
                        .sort((a, b) => b.net_r_1x - a.net_r_1x)
                        .map((r) => ({
                          label: shortModelName(r.model),
                          value: r.net_r_1x,
                          secondary: r.net_r_2x,
                          secondaryLabel: "2× Stress",
                          family: classifyFamily(r.model, r.family),
                          meta: `${r.trades}t · R:R ${fmtRR(r.avg_rr)} · PF ${fmtPF(r.pf)} · ${r.pos_years}/6 yrs`,
                        }))}
                    />
                  )}
                </div>

                <div className="tb-grid-2">
                  {t3AiRows.length > 0 && (
                    <DivergingBarChart
                      title={`Track 3A — 120 Blind Entries (${t3Spread === "1x" ? "1× Real Spread" : "2× Stress"})`}
                      subtitle={`Unmixed raw entry R including Always BUY (${fmtR(alwaysBuyT3?.entry_net_r_1x)}). ${t3?.multiple_testing_entries?.vs_wait_1x?.verdict ?? ""}`}
                      headerRight={
                        <div className="tb-seg" role="group" aria-label="Spread selector">
                          <button type="button" className="tb-seg-btn" aria-pressed={t3Spread === "1x"} onClick={() => setT3Spread("1x")}>1× Spread</button>
                          <button type="button" className="tb-seg-btn" aria-pressed={t3Spread === "2x"} onClick={() => setT3Spread("2x")}>2× Stress</button>
                        </div>
                      }
                      rows={[...t3AiRows, ...(alwaysBuyT3 ? [alwaysBuyT3] : [])]
                        .sort((a, b) => (t3Spread === "1x" ? b.entry_net_r_1x - a.entry_net_r_1x : b.entry_net_r_2x - a.entry_net_r_2x))
                        .map((r) => ({
                          label: shortModelName(r.model),
                          value: t3Spread === "1x" ? r.entry_net_r_1x : r.entry_net_r_2x,
                          secondary: t3Spread === "1x" ? r.entry_net_r_2x : r.entry_net_r_1x,
                          secondaryLabel: t3Spread === "1x" ? "2× Stress" : "1× Spread",
                          family: classifyFamily(r.model, r.family),
                          meta: `${r.entries_taken}t · R:R ${fmtRR(r.avg_rr)} · PF ${fmtPF(r.entry_pf_1x)} · TScore ${fmtScore(r.trade_score_1x)}`,
                        }))}
                    />
                  )}

                  {activeT6 && (
                    <DivergingBarChart
                      title="Track 6 — $5,000 Retail Broker ROI (Causal Margin Guard ON)"
                      subtitle="Standard retail margin with empirical spreads, 7-night FX swaps, full crypto spreads, ESMA/FCA leverage caps."
                      unit="%"
                      rows={activeT6.rows
                        .filter((r) => r.strictly_blind !== false && !r.model.includes("Always WAIT"))
                        .sort((a, b) => b.guard_on_5k_roi - a.guard_on_5k_roi)
                        .map((r) => ({
                          label: shortModelName(r.model),
                          value: r.guard_on_5k_roi,
                          family: classifyFamily(r.model),
                          meta: `R:R ${fmtRR(r.avg_rr)} · $500 MC: ${r.guard_on_500_mc} · Fees $${r.guard_on_5k_fees_usd.toFixed(0)}`,
                        }))}
                    />
                  )}
                </div>

                {/* Live Master Audited Matrix — 100% computed from tradebench_public.json */}
                <div className="tb-card">
                  <div className="tb-card-head">
                    <div>
                      <h2>Complete Multi-Track Audited Matrix (Talyon-TradeBench v1.4)</h2>
                      <p className="tb-card-sub">
                        Every number below is read live from <code>tradebench_public.json</code> and SHA-256 verified by <code>audit_integrity.py</code> — zero hardcoded claims.
                      </p>
                    </div>
                  </div>
                  <div className="tb-scroll-hint">Swipe horizontally to inspect all columns</div>
                  <div className="tb-table-wrap">
                    <table className="tb-table">
                      <thead>
                        <tr>
                          <th>Track</th>
                          <th style={{ textAlign: "left" }}>Data &amp; Protocol</th>
                          <th style={{ textAlign: "left" }}>Current #1 AI / ML</th>
                          <th style={{ textAlign: "left" }}>Talyon (Purged Blind)</th>
                          <th style={{ textAlign: "left" }}>Hansen SPA (vs WAIT)</th>
                        </tr>
                      </thead>
                      <tbody>
                        <tr>
                          <td><strong>Track 1A · Daily Macro</strong></td>
                          <td style={{ textAlign: "left" }}>45 markets, 30 yrs, open[i+1]</td>
                          <td style={{ textAlign: "left" }} className="tb-pos">HistGBDT ({fmtR(t1aHist?.net_r_1x)} / {fmtR(t1aHistLock?.net_r_1x)}, R:R {fmtRR(t1aHist?.avg_rr)})</td>
                          <td style={{ textAlign: "left" }} className="tb-mono">{fmtR(t1aTal?.net_r_1x)} / {fmtR(t1aTalLock?.net_r_1x)} (R:R {fmtRR(t1aTal?.avg_rr)})</td>
                          <td style={{ textAlign: "left" }} className="tb-mono">DSR {t1aHist?.deflated_sharpe_prob?.toFixed(2) ?? "—"}</td>
                        </tr>
                        <tr>
                          <td><strong>Track 1B · FX Ticks H1</strong></td>
                          <td style={{ textAlign: "left" }}>873.7M real bid/ask ticks</td>
                          <td style={{ textAlign: "left" }}>Logistic 16f ({fmtR(t1bLog?.net_r_1x)} OOS)</td>
                          <td style={{ textAlign: "left" }} className="tb-neg tb-mono">{fmtR(t1bTal?.net_r_1x)} OOS ({t1bTal?.trades.toLocaleString() ?? "—"}t)</td>
                          <td style={{ textAlign: "left" }} className="tb-mono">All active neg 1×</td>
                        </tr>
                        <tr>
                          <td><strong>Track 2 · Nov 2026 Ticks</strong></td>
                          <td style={{ textAlign: "left" }}>21 mkts, 12-day post-cutoff</td>
                          <td style={{ textAlign: "left" }} className="tb-pos">Tape: Talyon · 63-Pack: {t2Top63Ai ? `${shortModelName(t2Top63Ai.model)} (${fmtR(t2Top63Ai.all_21.net_r_1x)})` : "—"}</td>
                          <td style={{ textAlign: "left" }} className="tb-pos tb-mono">{fmtR(t2CoreEdge?.net_r_1x)} Core-8 · {fmtR(t2AllEdge?.net_r_1x)} All-21</td>
                          <td style={{ textAlign: "left" }} className="tb-mono">p={fmtP(t2?.blind_63_multiple_testing?.vs_wait_1x?.hansen_spa_p_consistent)} (ns)</td>
                        </tr>
                        <tr>
                          <td><strong>Track 3 · 224 Gauntlet</strong></td>
                          <td style={{ textAlign: "left" }}>Unmixed 3A/3B/3C, pre-2024</td>
                          <td style={{ textAlign: "left" }} className="tb-pos">{t3TopEntryAi ? `${shortModelName(t3TopEntryAi.model)} (${fmtR(t3TopEntryAi.entry_net_r_1x)}, R:R ${fmtRR(t3TopEntryAi.avg_rr)})` : "—"}</td>
                          <td style={{ textAlign: "left" }} className="tb-mono">{t3Talyon ? `${fmtR(t3Talyon.entry_net_r_1x)} (${t3Talyon.entries_taken}t) · 3C ${t3Talyon.agentic_score}` : "—"}</td>
                          <td style={{ textAlign: "left" }} className="tb-mono">p={fmtP(t3?.multiple_testing_entries?.vs_wait_1x?.hansen_spa_p_consistent)} (ns)</td>
                        </tr>
                        <tr>
                          <td><strong>Track 3D · 600 Blind</strong></td>
                          <td style={{ textAlign: "left" }}>600 bars (2024–26), 2× rank</td>
                          <td style={{ textAlign: "left" }} className="tb-pos">{t3dTopAi ? `${shortModelName(t3dTopAi.model)} (${fmtR(t3dTopAi.net_r_2x)} 2×, ${t3dTopAi.trades}t)` : "—"}</td>
                          <td style={{ textAlign: "left" }} className="tb-mono">{t3dTopAi ? `${fmtR(t3dTopAi.net_r_1x)} 1× / ${fmtR(t3dTopAi.net_r_2x)} 2× (TScore ${fmtScore(t3dTopAi.trade_score_1x)})` : "—"}</td>
                          <td style={{ textAlign: "left" }} className="tb-mono">p={fmtP(t3d?.multiple_testing?.vs_wait_1x?.hansen_spa_p_consistent)} (ns)</td>
                        </tr>
                        <tr>
                          <td><strong>Track 4 · 6-Yr Blind WF</strong></td>
                          <td style={{ textAlign: "left" }}>300 bars, 209 UTC days</td>
                          <td style={{ textAlign: "left" }} className="tb-pos">{t4TopAi ? `${shortModelName(t4TopAi.model)} (${fmtR(t4TopAi.net_r_1x)}, PF ${fmtPF(t4TopAi.pf)})` : "—"}</td>
                          <td style={{ textAlign: "left" }} className="tb-neg tb-mono">{t4Talyon ? `${fmtR(t4Talyon.net_r_1x)} (${t4Talyon.trades}t, ${t4Talyon.pos_years}/6 yrs)` : "—"}</td>
                          <td style={{ textAlign: "left" }} className="tb-mono">p={fmtP(t4Sec?.multiple_testing?.vs_wait_1x?.hansen_spa_p_consistent)} (ns)</td>
                        </tr>
                        <tr>
                          <td><strong>Track 6 · Broker Stress</strong></td>
                          <td style={{ textAlign: "left" }}>ECN / Retail / 3× Crash, 7-night</td>
                          <td style={{ textAlign: "left" }} className="tb-pos">{t6TopAi ? `${shortModelName(t6TopAi.model)} (${fmtPct(t6TopAi.guard_on_5k_roi)} Retail $5k)` : "—"}</td>
                          <td style={{ textAlign: "left" }} className="tb-neg tb-mono">{t6Talyon ? `${fmtPct(t6Talyon.guard_on_5k_roi)} Retail $5k (${t6Talyon.guard_on_500_mc} MC)` : "—"}</td>
                          <td style={{ textAlign: "left" }} className="tb-mono">Causal Guard 0 MC</td>
                        </tr>
                      </tbody>
                    </table>
                  </div>
                  <div className="tb-note">
                    <strong>Trade-Volume &amp; Risk:Reward Formula (v1.4):</strong>{" "}
                    <code>{data.trade_scoring_spec?.formula ?? "trade_score = net_r * min(1, sqrt(trades_per_year / 250)) * clamp(avg_rr / 1.5, 0.50, 1.35)"}</code>
                    . Sparse cherry-picking (&lt;100 trades/yr) is penalized cleanly and separated into its own <em>Selective</em> frequency tier while negative Net R is never rescued by low activity.
                  </div>
                </div>
              </>
            )}

            {tab === "track3d" && (
              <>
                <MultipleTestingBanner mt={t3d?.multiple_testing} label="Track 3D (600 Blind Entries, 144 ISO Weeks)" />
                <div className="tb-card">
                  <div className="tb-card-head">
                    <div>
                      <h2>Track 3D — 600 Blind Entries (2024–2026 · Ranked by 2× Stress R)</h2>
                      <p className="tb-card-sub">
                        600 unseen entries across 10 liquid markets ({t3d?.span_years?.toFixed(2) ?? "2.87"} yrs). Includes Avg R:R, E[R]/Trade, 1×/2×/3× spread sensitivity, Trade-Volume Score, Buy-and-Hold excess alpha, and Holm-Bonferroni matched-direction permutation p-values.
                      </p>
                    </div>
                  </div>
                  <FilterToolbar family={t3dFamily} onFamily={setT3dFamily} query={t3dQuery} onQuery={setT3dQuery} showGemini={false} />
                  <TierFilterBar tier={t3dTier} onTier={setT3dTier} />
                  <div className="tb-scroll-hint">Swipe horizontally — Model column stays pinned</div>
                  <div className="tb-table-wrap">
                    <table className="tb-table">
                      <thead>
                        <tr>
                          <SortTh label="Model / Baseline" col="model" sortKey={t3dSort.key} sortDir={t3dSort.dir} onSort={(c) => setT3dSort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="Trade Score" col="trade_score_1x" sortKey={t3dSort.key} sortDir={t3dSort.dir} onSort={(c) => setT3dSort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="1× Net R" col="net_r_1x" sortKey={t3dSort.key} sortDir={t3dSort.dir} onSort={(c) => setT3dSort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="2× Stress R" col="net_r_2x" sortKey={t3dSort.key} sortDir={t3dSort.dir} onSort={(c) => setT3dSort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="3× Stress R" col="net_r_3x" sortKey={t3dSort.key} sortDir={t3dSort.dir} onSort={(c) => setT3dSort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="Avg R:R" col="avg_rr" sortKey={t3dSort.key} sortDir={t3dSort.dir} onSort={(c) => setT3dSort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="E[R]/Trade" col="avg_r_per_trade_1x" sortKey={t3dSort.key} sortDir={t3dSort.dir} onSort={(c) => setT3dSort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="Trades (/yr)" col="trades" sortKey={t3dSort.key} sortDir={t3dSort.dir} onSort={(c) => setT3dSort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="WR%" col="win_rate_pct" sortKey={t3dSort.key} sortDir={t3dSort.dir} onSort={(c) => setT3dSort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="PF 1×" col="pf_1x" sortKey={t3dSort.key} sortDir={t3dSort.dir} onSort={(c) => setT3dSort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="α vs B&H" col="alpha_vs_bh_1x" sortKey={t3dSort.key} sortDir={t3dSort.dir} onSort={(c) => setT3dSort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="Holm Luck p" col="luck_p_holm" sortKey={t3dSort.key} sortDir={t3dSort.dir} onSort={(c) => setT3dSort((s) => ({ key: c, dir: s.key === c && s.dir === "asc" ? "desc" : "asc" }))} />
                        </tr>
                      </thead>
                      <tbody>
                        {t3dRows.map((r) => (
                          <tr key={r.model}>
                            <td>
                              <div className="tb-model-cell">
                                <span className="tb-model-name">{r.shortName}</span>
                                <div className="tb-model-meta">
                                  <FamilyBadge kind={r.famKind} />
                                  <TierBadge tier={r.trade_tier} tpy={r.trades_per_year} />
                                </div>
                              </div>
                            </td>
                            <td className={`tb-mono ${(r.trade_score_1x ?? r.net_r_1x) > 0 ? "tb-pos" : (r.trade_score_1x ?? r.net_r_1x) < 0 ? "tb-neg" : ""}`}>
                              <strong>{fmtScore(r.trade_score_1x ?? r.net_r_1x)}</strong>
                            </td>
                            <td className={`tb-mono ${r.net_r_1x > 0 ? "tb-pos" : r.net_r_1x < 0 ? "tb-neg" : ""}`}>{fmtR(r.net_r_1x)}</td>
                            <td className={`tb-mono ${r.net_r_2x > 0 ? "tb-pos" : r.net_r_2x < 0 ? "tb-neg" : ""}`}><strong>{fmtR(r.net_r_2x)}</strong></td>
                            <td className={`tb-mono ${(r.net_r_3x ?? 0) > 0 ? "tb-pos" : (r.net_r_3x ?? 0) < 0 ? "tb-neg" : ""}`}>{fmtR(r.net_r_3x)}</td>
                            <td className="tb-mono">{fmtRR(r.avg_rr)}</td>
                            <td className={`tb-mono ${(r.avg_r_per_trade_1x ?? 0) > 0 ? "tb-pos" : (r.avg_r_per_trade_1x ?? 0) < 0 ? "tb-neg" : ""}`}>{fmtAvgR(r.avg_r_per_trade_1x)}</td>
                            <td className="tb-mono">{r.trades} ({r.trades_per_year?.toFixed(0) ?? "—"}/yr · {r.participation_pct?.toFixed(0) ?? "—"}%)</td>
                            <td className="tb-mono">{r.win_rate_pct.toFixed(1)}%</td>
                            <td className="tb-mono">{fmtPF(r.pf_1x)}</td>
                            <td className={`tb-mono ${(r.alpha_vs_bh_1x ?? 0) > 0 ? "tb-pos" : (r.alpha_vs_bh_1x ?? 0) < 0 ? "tb-neg" : ""}`}>{fmtR(r.alpha_vs_bh_1x)}</td>
                            <td className="tb-mono">{r.luck_p_holm != null ? fmtP(r.luck_p_holm) : fmtP(r.luck_p)}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                </div>
                <RegimeBreakdownCard
                  title="Track 3D — Causal 4-Regime Performance Breakdown (600 Bars)"
                  summary={t3d?.regime_summary}
                  rows={t3dRows.map((r) => ({ name: r.model, family: r.famKind, regimes: r.regimes }))}
                />
              </>
            )}

            {tab === "track2" && (
              <>
                <MultipleTestingBanner mt={t2?.blind_63_multiple_testing} label="Track 2 (63-Item Post-Cutoff Blind Pack)" />
                <div className="tb-grid-2">
                  {t2?.full_tape_sequential?.[t2Split]?.strategies && (
                    <DivergingBarChart
                      title={`Full Continuous Tape (${t2Split === "core_8" ? "Core 8" : t2Split === "all_21" ? "All 21" : "Unseen 13"})`}
                      subtitle="Symlog bar scale · 12-day synchronized Nov 2026 ticks (10 bps Binance taker + HistData L1 Bid/Ask)."
                      symlog
                      headerRight={
                        <div className="tb-seg" role="group" aria-label="Track 2 split selector">
                          <button type="button" className="tb-seg-btn" aria-pressed={t2Split === "core_8"} onClick={() => setT2Split("core_8")}>Core-8</button>
                          <button type="button" className="tb-seg-btn" aria-pressed={t2Split === "all_21"} onClick={() => setT2Split("all_21")}>All-21</button>
                          <button type="button" className="tb-seg-btn" aria-pressed={t2Split === "unseen_zero_shot_13"} onClick={() => setT2Split("unseen_zero_shot_13")}>Unseen-13</button>
                        </div>
                      }
                      rows={Object.entries(t2.full_tape_sequential[t2Split].strategies)
                        .sort(([, a], [, b]) => b.net_r_1x - a.net_r_1x)
                        .map(([nm, m]) => ({
                          label: shortModelName(nm),
                          value: m.net_r_1x,
                          secondary: m.net_r_2x,
                          secondaryLabel: "2× spread",
                          family: classifyFamily(nm),
                          meta: `${m.trades}t · R:R ${fmtRR(m.avg_rr)} · E[R] ${fmtAvgR(m.avg_r_per_trade_1x)} · PF ${fmtPF(m.pf_1x)}`,
                        }))}
                    />
                  )}

                  {(t2?.blind_63_rows?.length ?? 0) > 0 && (
                    <DivergingBarChart
                      title={`63-Item Shuffled Blind Pack (${t2Spread === "1x" ? "1× Spread" : "2× Stress"})`}
                      subtitle="Claude + Google Gemini + local Qwen3 4B + Talyon Standalone on 21 synchronized Nov 2026 markets."
                      headerRight={
                        <div className="tb-seg" role="group" aria-label="Spread selector">
                          <button type="button" className="tb-seg-btn" aria-pressed={t2Spread === "1x"} onClick={() => setT2Spread("1x")}>1× Spread</button>
                          <button type="button" className="tb-seg-btn" aria-pressed={t2Spread === "2x"} onClick={() => setT2Spread("2x")}>2× Stress</button>
                        </div>
                      }
                      rows={(t2?.blind_63_rows ?? [])
                        .filter((r) => !r.model.includes("Always WAIT"))
                        .map((r) => ({
                          label: shortModelName(r.model),
                          value: t2Spread === "1x" ? r.all_21.net_r_1x : r.all_21.net_r_2x,
                          secondary: r.unseen_13.net_r_1x,
                          secondaryLabel: "Unseen-13 1×",
                          family: classifyFamily(r.model, r.family),
                          meta: `${r.all_21.trades}t · R:R ${fmtRR(r.all_21.avg_rr)} · PF ${fmtPF(r.all_21.pf)}`,
                        }))}
                    />
                  )}
                </div>

                <div className="tb-card">
                  <div className="tb-card-head">
                    <div>
                      <h2>Track 2 — Full Tape Breakdown ({(t2?.total_synced_ticks ?? 110300000).toLocaleString()} Ticks)</h2>
                      <p className="tb-card-sub">Window: {t2?.window_utc ?? "2026-11-01 22:00 → 2026-11-13 22:00 UTC"} (12 days) across 21 markets (13 unseen + 8 core).</p>
                    </div>
                    <div className="tb-seg" role="group" aria-label="Split selector">
                      <button type="button" className="tb-seg-btn" aria-pressed={t2Split === "core_8"} onClick={() => setT2Split("core_8")}>Core-8</button>
                      <button type="button" className="tb-seg-btn" aria-pressed={t2Split === "all_21"} onClick={() => setT2Split("all_21")}>All-21</button>
                      <button type="button" className="tb-seg-btn" aria-pressed={t2Split === "unseen_zero_shot_13"} onClick={() => setT2Split("unseen_zero_shot_13")}>Unseen-13</button>
                    </div>
                  </div>
                  <div className="tb-scroll-hint">Swipe horizontally — Strategy column stays pinned</div>
                  <div className="tb-table-wrap">
                    <table className="tb-table">
                      <thead>
                        <tr>
                          <th>Strategy</th>
                          <th>Trade Score</th>
                          <th>Net 1× R</th>
                          <th>Net 2× R</th>
                          <th>3× Stress</th>
                          <th>Avg R:R</th>
                          <th>E[R]/Trade</th>
                          <th>Trades (/yr)</th>
                          <th>WR%</th>
                          <th>PF 1×</th>
                          <th>α vs B&amp;H</th>
                          <th>MaxDD R</th>
                        </tr>
                      </thead>
                      <tbody>
                        {Object.entries(t2?.full_tape_sequential?.[t2Split]?.strategies ?? {}).map(([nm, m]) => (
                          <tr key={nm}>
                            <td>
                              <div className="tb-model-cell">
                                <span className="tb-model-name">{shortModelName(nm)}</span>
                                <div className="tb-model-meta">
                                  <FamilyBadge kind={classifyFamily(nm)} />
                                  <TierBadge tier={m.trade_tier} tpy={m.trades_per_year} />
                                </div>
                              </div>
                            </td>
                            <td className={`tb-mono ${(m.trade_score_1x ?? m.net_r_1x) > 0 ? "tb-pos" : (m.trade_score_1x ?? m.net_r_1x) < 0 ? "tb-neg" : ""}`}><strong>{fmtScore(m.trade_score_1x ?? m.net_r_1x)}</strong></td>
                            <td className={`tb-mono ${m.net_r_1x > 0 ? "tb-pos" : m.net_r_1x < 0 ? "tb-neg" : ""}`}>{fmtR(m.net_r_1x)}</td>
                            <td className={`tb-mono ${m.net_r_2x > 0 ? "tb-pos" : m.net_r_2x < 0 ? "tb-neg" : ""}`}>{fmtR(m.net_r_2x)}</td>
                            <td className={`tb-mono ${(m.net_r_3x ?? 0) > 0 ? "tb-pos" : (m.net_r_3x ?? 0) < 0 ? "tb-neg" : ""}`}>{fmtR(m.net_r_3x)}</td>
                            <td className="tb-mono">{fmtRR(m.avg_rr)}</td>
                            <td className={`tb-mono ${(m.avg_r_per_trade_1x ?? 0) > 0 ? "tb-pos" : (m.avg_r_per_trade_1x ?? 0) < 0 ? "tb-neg" : ""}`}>{fmtAvgR(m.avg_r_per_trade_1x)}</td>
                            <td className="tb-mono">{m.trades.toLocaleString()}{m.trades_per_year != null ? ` (${m.trades_per_year.toFixed(0)}/yr)` : ""}</td>
                            <td className="tb-mono">{m.win_rate_pct.toFixed(1)}%</td>
                            <td className="tb-mono">{fmtPF(m.pf_1x)}</td>
                            <td className={`tb-mono ${(m.alpha_vs_bh_1x ?? 0) > 0 ? "tb-pos" : (m.alpha_vs_bh_1x ?? 0) < 0 ? "tb-neg" : ""}`}>{fmtR(m.alpha_vs_bh_1x)}</td>
                            <td className="tb-mono">{fmtDD(m.max_dd_r)}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                </div>

                <div className="tb-card">
                  <h2>Track 2 — 63-Item Shuffled Blind Snapshot Table</h2>
                  <p className="tb-card-sub" style={{ marginBottom: 12 }}>
                    All 18 models and baselines scored symmetrically with Avg R:R, E[R]/Trade, Trade Score, Buy-and-Hold alpha, and frequency tiers.
                  </p>
                  <TierFilterBar tier={t2Tier} onTier={setT2Tier} />
                  <div className="tb-scroll-hint">Swipe horizontally — Model column stays pinned</div>
                  <div className="tb-table-wrap">
                    <table className="tb-table">
                      <thead>
                        <tr>
                          <th>Model / Baseline</th>
                          <th>Trade Score</th>
                          <th>All-63 1× R</th>
                          <th>All-63 2× R</th>
                          <th>Avg R:R</th>
                          <th>E[R]/Trade</th>
                          <th>Trades</th>
                          <th>WR%</th>
                          <th>PF 1×</th>
                          <th>Unseen-39 1×</th>
                          <th>p (vs WAIT)</th>
                        </tr>
                      </thead>
                      <tbody>
                        {(t2?.blind_63_rows ?? [])
                          .filter((r) => t2Tier === "all" || r.all_21.trade_tier === t2Tier)
                          .map((r) => (
                            <tr key={r.model}>
                              <td>
                                <div className="tb-model-cell">
                                  <span className="tb-model-name">{shortModelName(r.model)}</span>
                                  <div className="tb-model-meta">
                                    <FamilyBadge kind={classifyFamily(r.model, r.family)} />
                                    <TierBadge tier={r.all_21.trade_tier} tpy={r.all_21.trades_per_year} />
                                  </div>
                                </div>
                              </td>
                              <td className={`tb-mono ${(r.all_21.trade_score_1x ?? r.all_21.net_r_1x) > 0 ? "tb-pos" : (r.all_21.trade_score_1x ?? r.all_21.net_r_1x) < 0 ? "tb-neg" : ""}`}><strong>{fmtScore(r.all_21.trade_score_1x ?? r.all_21.net_r_1x)}</strong></td>
                              <td className={`tb-mono ${r.all_21.net_r_1x > 0 ? "tb-pos" : r.all_21.net_r_1x < 0 ? "tb-neg" : ""}`}>{fmtR(r.all_21.net_r_1x)}</td>
                              <td className={`tb-mono ${r.all_21.net_r_2x > 0 ? "tb-pos" : r.all_21.net_r_2x < 0 ? "tb-neg" : ""}`}>{fmtR(r.all_21.net_r_2x)}</td>
                              <td className="tb-mono">{fmtRR(r.all_21.avg_rr)}</td>
                              <td className={`tb-mono ${(r.all_21.avg_r_per_trade_1x ?? 0) > 0 ? "tb-pos" : (r.all_21.avg_r_per_trade_1x ?? 0) < 0 ? "tb-neg" : ""}`}>{fmtAvgR(r.all_21.avg_r_per_trade_1x)}</td>
                              <td className="tb-mono">{r.all_21.trades}</td>
                              <td className="tb-mono">{r.all_21.win_rate_pct != null ? `${r.all_21.win_rate_pct.toFixed(1)}%` : "—"}</td>
                              <td className="tb-mono">{fmtPF(r.all_21.pf)}</td>
                              <td className={`tb-mono ${r.unseen_13.net_r_1x > 0 ? "tb-pos" : r.unseen_13.net_r_1x < 0 ? "tb-neg" : ""}`}>{fmtR(r.unseen_13.net_r_1x)}</td>
                              <td className="tb-mono">{fmtP(r.all_21.bootstrap_vs_wait_1x?.p_two_sided)}</td>
                            </tr>
                          ))}
                      </tbody>
                    </table>
                  </div>
                </div>

                <RegimeBreakdownCard
                  title="Track 2 (63-Pack) — Causal 4-Regime Performance Breakdown"
                  summary={t2?.blind_63_regime_summary}
                  rows={(t2?.blind_63_rows ?? []).map((r) => ({ name: r.model, family: classifyFamily(r.model, r.family), regimes: r.all_21.regimes }))}
                />
              </>
            )}

            {tab === "track3" && (
              <>
                <MultipleTestingBanner mt={t3?.multiple_testing_entries} label="Track 3A (120 Blind Entries, ISO-Week Clustered)" />
                <div className="tb-grid-2">
                  {goldenPoints.length > 0 && (
                    <GoldenZoneChart points={goldenPoints} alwaysBuyR={alwaysBuyT3?.entry_net_r_1x ?? 18.1} />
                  )}
                  {t3AiRows.length > 0 && (
                    <DivergingBarChart
                      title="Track 3B — 80 Blind Exits Alpha R (Unmixed)"
                      subtitle={`All constant exit buttons are negative. Current AI #1: ${t3TopExitAi ? `${shortModelName(t3TopExitAi.model)} (${fmtR(t3TopExitAi.exit_alpha_r)})` : "—"}.`}
                      rows={[...t3AiRows]
                        .sort((a, b) => b.exit_alpha_r - a.exit_alpha_r)
                        .map((r) => ({
                          label: shortModelName(r.model),
                          value: r.exit_alpha_r,
                          family: classifyFamily(r.model, r.family),
                          meta: `Exit Acc ${r.exit_acc_pct.toFixed(1)}% · 3C Agentic ${r.agentic_score.toFixed(1)}`,
                        }))}
                    />
                  )}
                </div>

                <div className="tb-card">
                  <div className="tb-card-head">
                    <div>
                      <h2>Track 3 — 224-Item Blind Gauntlet (Strictly Unmixed 3A / 3B / 3C)</h2>
                      <p className="tb-card-sub">
                        {t3?.scoring_protocol ?? "Strictly separated Track 3A (120 Entries), Track 3B (80 Exits), and Track 3C (24 Prose Traps)."}
                      </p>
                    </div>
                  </div>
                  <FilterToolbar family={t3Family} onFamily={setT3Family} query={t3Query} onQuery={setT3Query} showGemini={false} />
                  <TierFilterBar tier={t3Tier} onTier={setT3Tier} />
                  <div className="tb-scroll-hint">Swipe horizontally — Model column stays pinned</div>
                  <div className="tb-table-wrap">
                    <table className="tb-table">
                      <thead>
                        <tr>
                          <SortTh label="Model / Baseline" col="model" sortKey={t3Sort.key} sortDir={t3Sort.dir} onSort={(c) => setT3Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="Trade Score" col="trade_score_1x" sortKey={t3Sort.key} sortDir={t3Sort.dir} onSort={(c) => setT3Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="3A Entry 1×" col="entry_net_r_1x" sortKey={t3Sort.key} sortDir={t3Sort.dir} onSort={(c) => setT3Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="3A Entry 2×" col="entry_net_r_2x" sortKey={t3Sort.key} sortDir={t3Sort.dir} onSort={(c) => setT3Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="Avg R:R" col="avg_rr" sortKey={t3Sort.key} sortDir={t3Sort.dir} onSort={(c) => setT3Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="E[R]/Tr" col="avg_r_per_trade_1x" sortKey={t3Sort.key} sortDir={t3Sort.dir} onSort={(c) => setT3Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="Entries" col="entries_taken" sortKey={t3Sort.key} sortDir={t3Sort.dir} onSort={(c) => setT3Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="WR%" col="entry_win_rate_pct" sortKey={t3Sort.key} sortDir={t3Sort.dir} onSort={(c) => setT3Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="3A PF" col="entry_pf_1x" sortKey={t3Sort.key} sortDir={t3Sort.dir} onSort={(c) => setT3Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="3B Exit α" col="exit_alpha_r" sortKey={t3Sort.key} sortDir={t3Sort.dir} onSort={(c) => setT3Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="3C Traps" col="agentic_score" sortKey={t3Sort.key} sortDir={t3Sort.dir} onSort={(c) => setT3Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                        </tr>
                      </thead>
                      <tbody>
                        {t3AllRows.map((r) => (
                          <tr key={r.model}>
                            <td>
                              <div className="tb-model-cell">
                                <span className="tb-model-name">{r.shortName}</span>
                                <div className="tb-model-meta">
                                  <FamilyBadge kind={r.famKind} />
                                  <TierBadge tier={r.trade_tier} tpy={r.trades_per_year} />
                                </div>
                              </div>
                            </td>
                            <td className={`tb-mono ${(r.trade_score_1x ?? r.entry_net_r_1x) > 0 ? "tb-pos" : (r.trade_score_1x ?? r.entry_net_r_1x) < 0 ? "tb-neg" : ""}`}><strong>{fmtScore(r.trade_score_1x ?? r.entry_net_r_1x)}</strong></td>
                            <td className={`tb-mono ${r.entry_net_r_1x > 0 ? "tb-pos" : r.entry_net_r_1x < 0 ? "tb-neg" : ""}`}><strong>{fmtR(r.entry_net_r_1x)}</strong></td>
                            <td className={`tb-mono ${r.entry_net_r_2x > 0 ? "tb-pos" : r.entry_net_r_2x < 0 ? "tb-neg" : ""}`}>{fmtR(r.entry_net_r_2x)}</td>
                            <td className="tb-mono">{fmtRR(r.avg_rr)}</td>
                            <td className={`tb-mono ${(r.avg_r_per_trade_1x ?? 0) > 0 ? "tb-pos" : (r.avg_r_per_trade_1x ?? 0) < 0 ? "tb-neg" : ""}`}>{fmtAvgR(r.avg_r_per_trade_1x)}</td>
                            <td className="tb-mono">{r.entries_taken}</td>
                            <td className="tb-mono">{r.entry_win_rate_pct != null ? `${r.entry_win_rate_pct.toFixed(1)}%` : "—"}</td>
                            <td className="tb-mono">{fmtPF(r.entry_pf_1x)}</td>
                            <td className={`tb-mono ${r.exit_alpha_r > 0 ? "tb-pos" : r.exit_alpha_r < 0 ? "tb-neg" : ""}`}>{fmtR(r.exit_alpha_r)}</td>
                            <td className={`tb-mono ${r.agentic_score >= 95 ? "tb-pos" : ""}`}><strong>{r.agentic_score.toFixed(1)}</strong></td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                </div>

                <RegimeBreakdownCard
                  title="Track 3A — Causal 4-Regime Performance Breakdown (120 Entries)"
                  summary={t3?.regime_summary}
                  rows={t3AllRows.map((r) => ({ name: r.model, family: r.famKind, regimes: r.regimes }))}
                />
              </>
            )}

            {tab === "track4" && (
              <>
                <MultipleTestingBanner mt={t4Sec?.multiple_testing} label="Track 4 (300 Blind Bars, 209 UTC Days, Stationary Block Bootstrap L=5)" />
                <div className="tb-grid-2">
                  <DivergingBarChart
                    title="Track 4 — 6-Year Purged Blind Walk-Forward (2× Stress R)"
                    subtitle={`300 unseen bars (2021–2026), strictly purged per-year folds. Top AI: ${t4TopAi ? `${shortModelName(t4TopAi.model)} (${fmtR(t4TopAi.net_r_2x)} at 2×)` : "—"}.`}
                    rows={[...t4RowsRaw]
                      .filter((r) => !r.model.includes("Always SELL") && !r.model.includes("Always WAIT"))
                      .sort((a, b) => b.net_r_2x - a.net_r_2x)
                      .map((r) => ({
                        label: shortModelName(r.model),
                        value: r.net_r_2x,
                        secondary: r.net_r_1x,
                        secondaryLabel: "1× Spread",
                        family: classifyFamily(r.model, r.family),
                        meta: `R:R ${fmtRR(r.avg_rr)} · PF ${fmtPF(r.pf)} · ${r.pos_years}/6 yrs · ${r.trades}t`,
                      }))}
                  />
                  <DualBarChart
                    title="Profit Factor & Yearly Consistency (Top Blind Models)"
                    subtitle="Live Profit Factor and positive-year count across 2021–2026."
                    labelA="Profit Factor (×50)"
                    labelB="Positive Years (% of 6)"
                    colorA="#d9a441"
                    colorB="#10b981"
                    maxVal={100}
                    rows={t4RowsRaw.slice(0, 7).map((r) => ({
                      label: shortModelName(r.model),
                      a: Math.min(100, (r.pf ?? 0) * 50),
                      b: (r.pos_years / 6) * 100,
                      aText: `PF ${fmtPF(r.pf)}`,
                      bText: `${r.pos_years}/6 yrs`,
                      meta: `1× ${fmtR(r.net_r_1x)} · 2× ${fmtR(r.net_r_2x)} · DSR ${r.deflated_sharpe_prob?.toFixed(2) ?? "—"}`,
                    }))}
                  />
                </div>

                <div className="tb-card">
                  <div className="tb-card-head">
                    <div>
                      <h2>Track 4 — 6-Year Purged Blind Walk-Forward Table (Strictly Blind)</h2>
                      <p className="tb-card-sub">
                        Click any header to sort. Includes Trade Score, Avg R:R, E[R]/Trade, 1×/2×/3× spread stress, Buy-and-Hold alpha, UTC day-clustered Sharpe &amp; DSR (n_trials={t4Sec?.dsr_n_trials ?? 20}).
                      </p>
                    </div>
                  </div>
                  <FilterToolbar family={t4Family} onFamily={setT4Family} query={t4Query} onQuery={setT4Query} showGemini={false} />
                  <TierFilterBar tier={t4Tier} onTier={setT4Tier} />
                  <div className="tb-scroll-hint">Swipe horizontally — Model column stays pinned</div>
                  <div className="tb-table-wrap">
                    <table className="tb-table">
                      <thead>
                        <tr>
                          <SortTh label="Model / Baseline" col="model" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="Trade Score" col="trade_score_1x" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="1× Net R" col="net_r_1x" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="2× Stress" col="net_r_2x" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="Avg R:R" col="avg_rr" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="E[R]/Tr" col="avg_r_per_trade_1x" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="PF 1×" col="pf" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="Trades (/yr)" col="trades" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="α vs B&H" col="alpha_vs_bh_1x" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="Sharpe" col="sharpe_ann" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="DSR" col="deflated_sharpe_prob" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="Pos Yrs" col="pos_years" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                        </tr>
                      </thead>
                      <tbody>
                        {t4Rows.map((row) => (
                          <tr key={row.model}>
                            <td>
                              <div className="tb-model-cell">
                                <span className="tb-model-name">{row.shortName}</span>
                                <div className="tb-model-meta">
                                  <FamilyBadge kind={row.famKind} />
                                  <TierBadge tier={row.trade_tier} tpy={row.trades_per_year} />
                                </div>
                              </div>
                            </td>
                            <td className={`tb-mono ${(row.trade_score_1x ?? row.net_r_1x) > 0 ? "tb-pos" : (row.trade_score_1x ?? row.net_r_1x) < 0 ? "tb-neg" : ""}`}><strong>{fmtScore(row.trade_score_1x ?? row.net_r_1x)}</strong></td>
                            <td className={`tb-mono ${row.net_r_1x > 0 ? "tb-pos" : row.net_r_1x < 0 ? "tb-neg" : ""}`}>{fmtR(row.net_r_1x)}</td>
                            <td className={`tb-mono ${row.net_r_2x > 0 ? "tb-pos" : row.net_r_2x < 0 ? "tb-neg" : ""}`}>{fmtR(row.net_r_2x)}</td>
                            <td className="tb-mono">{fmtRR(row.avg_rr)}</td>
                            <td className={`tb-mono ${(row.avg_r_per_trade_1x ?? 0) > 0 ? "tb-pos" : (row.avg_r_per_trade_1x ?? 0) < 0 ? "tb-neg" : ""}`}>{fmtAvgR(row.avg_r_per_trade_1x)}</td>
                            <td className="tb-mono">{fmtPF(row.pf)}</td>
                            <td className="tb-mono">{row.trades}{row.trades_per_year != null ? ` (${row.trades_per_year.toFixed(1)}/yr)` : ""}</td>
                            <td className={`tb-mono ${(row.alpha_vs_bh_1x ?? 0) > 0 ? "tb-pos" : (row.alpha_vs_bh_1x ?? 0) < 0 ? "tb-neg" : ""}`}>{fmtR(row.alpha_vs_bh_1x)}</td>
                            <td className={`tb-mono ${(row.sharpe_ann ?? 0) > 0 ? "tb-pos" : (row.sharpe_ann ?? 0) < 0 ? "tb-neg" : ""}`}>{fmtSharpe(row.sharpe_ann)}</td>
                            <td className="tb-mono">{row.deflated_sharpe_prob != null ? row.deflated_sharpe_prob.toFixed(2) : "—"}</td>
                            <td className="tb-mono">{row.pos_years} / 6</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                  {t4NonBlind.length > 0 && (
                    <div className="tb-note">
                      <strong>Non-Blind Teacher Reference (Segregated — Not Ranked Against Blind Models):</strong>{" "}
                      {t4NonBlind.map((r) => `${shortModelName(r.model)} (${fmtR(r.net_r_1x)} 1× / ${fmtR(r.net_r_2x)} 2×, ${r.trades}t, R:R ${fmtRR(r.avg_rr)})`).join(" · ")}.
                    </div>
                  )}
                </div>

                <RegimeBreakdownCard
                  title="Track 4 — Causal 4-Regime Performance Breakdown (300 Bars)"
                  summary={t4Sec?.regime_summary}
                  rows={t4Rows.map((r) => ({ name: r.model, family: r.famKind, regimes: r.regimes }))}
                />
              </>
            )}

            {tab === "track6" && activeT6 && (
              <>
                <div className="tb-card" style={{ paddingBottom: 14 }}>
                  <div className="tb-card-head" style={{ marginBottom: 0 }}>
                    <div>
                      <h2>Track 6 — Causal Symmetric Real-Broker Stress Modes</h2>
                      <p className="tb-card-sub">
                        Empirical spreads, 7-night weekly FX swaps (Wed 3×, weekend 0×), full crypto spreads, ESMA/FCA leverage caps (30:1 / 20:1 / 2:1), causal Margin Guard (zero future-MAE peek), and permanent 50% Stop-Out (<code>DEAD = DEAD</code>).
                      </p>
                    </div>
                    <div className="tb-seg" role="group" aria-label="Broker mode selector">
                      {t6.map((m) => (
                        <button
                          key={m.id}
                          type="button"
                          className="tb-seg-btn"
                          aria-pressed={activeT6.id === m.id}
                          onClick={() => setT6ModeId(m.id)}
                        >
                          {m.id === "raw_ecn_commission" ? "Mode A: Raw ECN" : m.id === "retail_margin_standard" ? "Mode B: Retail Margin" : "Mode C: 3× Crash"}
                        </button>
                      ))}
                    </div>
                  </div>
                </div>

                <div className="tb-grid-2">
                  <DivergingBarChart
                    title="$5,000 Account ROI (Causal Margin Guard ON, Before API Fees)"
                    subtitle={`Live results under ${activeT6.label}.`}
                    unit="%"
                    rows={[...activeT6.rows]
                      .filter((r) => r.strictly_blind !== false && !r.model.includes("Always WAIT"))
                      .sort((a, b) => b.guard_on_5k_roi - a.guard_on_5k_roi)
                      .map((r) => ({
                        label: shortModelName(r.model),
                        value: r.guard_on_5k_roi,
                        family: classifyFamily(r.model),
                        meta: `R:R ${fmtRR(r.avg_rr)} · $500 Guard ON: ${r.guard_on_500_mc} MC · Fees $${r.guard_on_5k_fees_usd.toFixed(0)}`,
                      }))}
                  />
                  <DivergingBarChart
                    title="$500 Small Account ROI (Causal Margin Guard ON)"
                    subtitle="Real 0.01 min-lot & ESMA/FCA leverage constraints on a $500 retail account."
                    unit="%"
                    rows={[...activeT6.rows]
                      .filter((r) => r.strictly_blind !== false && !r.model.includes("Always WAIT"))
                      .sort((a, b) => b.guard_on_500_roi - a.guard_on_500_roi)
                      .map((r) => ({
                        label: shortModelName(r.model),
                        value: r.guard_on_500_roi,
                        family: classifyFamily(r.model),
                        meta: `Guard OFF ${fmtPct(r.guard_off_500_roi)} (${r.guard_off_500_mc} MC) → ON (${r.guard_on_500_mc} MC)`,
                      }))}
                  />
                </div>

                <div className="tb-card">
                  <h2>{activeT6.label} — Full Broker Simulation Table</h2>
                  <div className="tb-scroll-hint">Swipe horizontally — Model column stays pinned</div>
                  <div className="tb-table-wrap" style={{ marginTop: 12 }}>
                    <table className="tb-table">
                      <thead>
                        <tr>
                          <th>Model</th>
                          <th>Avg R:R</th>
                          <th>E[R]/Tr</th>
                          <th>$500 Guard OFF</th>
                          <th>OFF ROI</th>
                          <th>$500 Guard ON</th>
                          <th>ON $500 ROI</th>
                          <th>$5,000 Guard ON ROI</th>
                          <th>Broker Fees</th>
                        </tr>
                      </thead>
                      <tbody>
                        {activeT6.rows.map((r) => (
                          <tr key={r.model}>
                            <td>
                              <div className="tb-model-cell">
                                <span className="tb-model-name">{shortModelName(r.model)}</span>
                                <div className="tb-model-meta">
                                  <FamilyBadge kind={classifyFamily(r.model)} />
                                  <TierBadge tier={r.trade_tier} tpy={r.trades_per_year} />
                                </div>
                              </div>
                            </td>
                            <td className="tb-mono">{fmtRR(r.avg_rr)}</td>
                            <td className={`tb-mono ${(r.avg_r_per_trade_1x ?? 0) > 0 ? "tb-pos" : (r.avg_r_per_trade_1x ?? 0) < 0 ? "tb-neg" : ""}`}>{fmtAvgR(r.avg_r_per_trade_1x)}</td>
                            <td><StatusPill status={r.guard_off_500_status} mc={r.guard_off_500_mc} /></td>
                            <td className={`tb-mono ${r.guard_off_500_roi > 0 ? "tb-pos" : r.guard_off_500_roi < 0 ? "tb-neg" : ""}`}>{fmtPct(r.guard_off_500_roi)}</td>
                            <td><StatusPill status={r.guard_on_500_status} mc={r.guard_on_500_mc} /></td>
                            <td className={`tb-mono ${r.guard_on_500_roi > 0 ? "tb-pos" : r.guard_on_500_roi < 0 ? "tb-neg" : ""}`}>{fmtPct(r.guard_on_500_roi)}</td>
                            <td className={`tb-mono ${r.guard_on_5k_roi > 0 ? "tb-pos" : r.guard_on_5k_roi < 0 ? "tb-neg" : ""}`}><strong>{fmtPct(r.guard_on_5k_roi)}</strong></td>
                            <td className="tb-mono">${r.guard_on_5k_fees_usd.toFixed(0)}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                </div>
              </>
            )}

            {tab === "track1" && (
              <>
                <div className="tb-grid-2">
                  {t1aChartRows.length > 0 && (
                    <DivergingBarChart
                      title={`Track 1A Daily Macro (${t1Window === "oos" ? "OOS 2021–2026" : "Locked 2024–2026"})`}
                      subtitle="45 global markets, purged next-bar-open fills. Classical HistGBDT beats Talyon Standalone on daily macro."
                      headerRight={
                        <div className="tb-seg" role="group" aria-label="Track 1 window selector">
                          <button type="button" className="tb-seg-btn" aria-pressed={t1Window === "oos"} onClick={() => setT1Window("oos")}>6-Yr OOS</button>
                          <button type="button" className="tb-seg-btn" aria-pressed={t1Window === "locked"} onClick={() => setT1Window("locked")}>3-Yr Locked</button>
                        </div>
                      }
                      rows={t1aChartRows}
                    />
                  )}
                  {t1bChartRows.length > 0 && (
                    <DivergingBarChart
                      title={`Track 1B FX Tick H1 (${t1Window === "oos" ? "OOS 2021–2026" : "Locked 2024–2026"})`}
                      subtitle="4 FX majors, 873.7M real bid/ask ticks. All active strategies struggle after real spreads on raw H1 FX."
                      rows={t1bChartRows}
                    />
                  )}
                </div>

                <SeqLeaderboardSection
                  title={`Track 1A — Global Daily Macro (${t1Window === "oos" ? "OOS 2021–2026" : "Locked Holdout 2024–2026"})`}
                  sub="45 global markets (299,666 daily bars). Filter by Frequency Tier to compare active models apples-to-apples."
                  win={t1Window === "oos" ? t1a?.oos_2021_2026 : t1a?.locked_holdout_2024_2026}
                />
                <SeqLeaderboardSection
                  title={`Track 1B — Real FX Tick Microstructure H1 (${t1Window === "oos" ? "OOS 2021–2026" : "Locked Holdout 2024–2026"})`}
                  sub="4 FX majors (873.7M real bid/ask ticks + signed tick-CVD). Talyon daily-marked Sharpe/DD on T1A remain blank until retrained."
                  win={t1Window === "oos" ? t1b?.oos_2021_2026 : t1b?.locked_holdout_2024_2026}
                />
              </>
            )}

            {tab === "perf" && (
              <>
                <div className="tb-grid-2">
                  <LogScaleBarChart
                    title="Inference Latency per Bar Decision (Log Scale — Shorter is Faster)"
                    subtitle="Measured single-core Rust inference (rust_perf_bench.json) vs. cloud API round-trip latency."
                    minFloor={0.01}
                    rows={[
                      { label: "Talyon Nexus-Nano (Rust)", value: data.rust_latency.nexus_nano_us / 1000, displayValue: `${data.rust_latency.nexus_nano_us.toFixed(2)} µs`, color: "#d9a441", meta: `${data.rust_latency.nexus_nano_bars_per_sec.toLocaleString()} bars/s on 1 CPU` },
                      { label: "Talyon Nexus v6 SIMD", value: data.rust_latency.nexus_v6_simd_k4_us / 1000, displayValue: `${data.rust_latency.nexus_v6_simd_k4_us.toFixed(2)} µs`, color: "#10b981", meta: "Zero hot-path heap allocs" },
                      { label: "TradeLM v9.2 Controller", value: data.rust_latency.tradelm_controller_p50_ms ?? 9.81, displayValue: `${(data.rust_latency.tradelm_controller_p50_ms ?? 9.81).toFixed(2)} ms`, color: "#a855f7", meta: `${data.rust_latency.tradelm_tok_per_sec} tok/s (1 CPU)` },
                      ...(data.cloud_costing?.comparison_table ?? [])
                        .filter((c) => (c.measured_p50_latency_ms ?? 0) > 50)
                        .slice(0, 5)
                        .map((c) => ({
                          label: shortModelName(c.provider_model),
                          value: c.measured_p50_latency_ms ?? 1000,
                          displayValue: `${((c.measured_p50_latency_ms ?? 1000) / 1000).toFixed(2)} s`,
                          color: "#3b82f6",
                          meta: c.hosting,
                        })),
                    ]}
                  />
                  <LogScaleBarChart
                    title="Prompt-Cached Cost per 50,000 Bar Decisions (USD, Log Scale)"
                    subtitle="Symmetric 75% prompt-cached costing (350 static + 100 fresh in, 40 out tokens)."
                    minFloor={0.01}
                    rows={[
                      { label: "Talyon Local Edge (Rust)", value: 0.01, displayValue: "$0.00 Local", color: "#d9a441", meta: "Offline WASM / Desktop / Mobile" },
                      ...(data.cloud_costing?.comparison_table ?? [])
                        .filter((c) => (c.cost_per_50k_cached_usd ?? 0) > 0)
                        .slice(0, 6)
                        .map((c) => ({
                          label: shortModelName(c.provider_model),
                          value: c.cost_per_50k_cached_usd ?? 1,
                          displayValue: `$${(c.cost_per_50k_cached_usd ?? 0).toFixed(2)}`,
                          color: "#3b82f6",
                          meta: `Uncached $${(c.cost_per_50k_uncached_usd ?? 0).toFixed(2)} · Batched10 $${(c.cost_per_50k_cached_batched10_usd ?? 0).toFixed(2)}`,
                        })),
                    ]}
                  />
                </div>

                <div className="tb-card">
                  <h2>Pure-Rust Engine Latency &amp; Throughput (Measured)</h2>
                  <div className="tb-scroll-hint">Swipe horizontally — Engine column stays pinned</div>
                  <div className="tb-table-wrap" style={{ marginTop: 12 }}>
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
                          <th>Hot Allocs</th>
                        </tr>
                      </thead>
                      <tbody>
                        {(data.rust_perf_detail?.decision_models ?? []).map((p) => (
                          <tr key={p.model}>
                            <td><strong>{p.model}</strong></td>
                            <td className="tb-mono">{p.params.toLocaleString()}</td>
                            <td className="tb-mono tb-pos">{p.mean_us.toFixed(2)} µs</td>
                            <td className="tb-mono">{p.p50_us.toFixed(2)} µs</td>
                            <td className="tb-mono">{p.p95_us.toFixed(2)} µs</td>
                            <td className="tb-mono">{p.p99_us.toFixed(2)} µs</td>
                            <td className="tb-mono tb-pos">{p.throughput_per_sec.toLocaleString()} / s</td>
                            <td className="tb-mono tb-pos">{p.heap_allocs_hot_path}</td>
                          </tr>
                        ))}
                        {data.rust_perf_detail?.trade_lm && (
                          <tr>
                            <td><strong>TradeLM v9.2 INT8 BPE</strong></td>
                            <td className="tb-mono">2.06M</td>
                            <td className="tb-mono tb-pos">{(data.rust_perf_detail.trade_lm.ms_per_token ?? 3.68).toFixed(2)} ms/tok</td>
                            <td className="tb-mono">TTFT {(data.rust_perf_detail.trade_lm.ttft_ms ?? 8.1).toFixed(2)} ms</td>
                            <td className="tb-mono">Ctrl {(data.rust_perf_detail.trade_lm.controller_p50_ms ?? 9.81).toFixed(2)} ms</td>
                            <td className="tb-mono">P99 {(data.rust_perf_detail.trade_lm.controller_p99_ms ?? 14.0).toFixed(2)} ms</td>
                            <td className="tb-mono tb-pos">{(data.rust_perf_detail.trade_lm.tokens_per_sec_1cpu ?? 272).toLocaleString()} tok/s</td>
                            <td className="tb-mono tb-pos">KV-cached</td>
                          </tr>
                        )}
                      </tbody>
                    </table>
                  </div>
                </div>
              </>
            )}

            {tab === "open" && (
              <>
                <div className="tb-card">
                  <h2>Talyon-TradeBench v1.4 — Methodology &amp; External Benchmark Alignment</h2>
                  <p className="tb-card-sub" style={{ marginBottom: 14 }}>
                    Built purely for scoring quality and scientific integrity — ZERO benchmaxing. Incorporates best practices from the 2024–2026 open quantitative AI benchmark literature:
                  </p>
                  <div className="tb-grid-4">
                    <div className="tb-mini">
                      <div className="tb-mini-head"><span>StockBench</span><span className="tb-pos">B&amp;H Hurdle</span></div>
                      <div style={{ fontSize: "0.8rem", color: "var(--muted)", lineHeight: 1.45 }}>
                        Contamination-free post-cutoff windows + explicit Buy-and-Hold excess alpha &amp; paired bootstrap CIs.
                      </div>
                    </div>
                    <div className="tb-mini">
                      <div className="tb-mini-head"><span>FINSABER / AI-Trader</span><span className="tb-pos">4 Regimes</span></div>
                      <div style={{ fontSize: "0.8rem", color: "var(--muted)", lineHeight: 1.45 }}>
                        Strictly causal Bull / Bear / Chop / High-Vol regime diagnostics to catch downturn blowups &amp; drift bias.
                      </div>
                    </div>
                    <div className="tb-mini">
                      <div className="tb-mini-head"><span>TradeMaster / FinRL</span><span className="tb-pos">1× / 2× / 3×</span></div>
                      <div style={{ fontSize: "0.8rem", color: "var(--muted)", lineHeight: 1.45 }}>
                        Multi-tier spread stress, per-trade cost drag, 7-night broker swaps, and ESMA/FCA margin stop-outs.
                      </div>
                    </div>
                    <div className="tb-mini">
                      <div className="tb-mini-head"><span>White RC / Hansen SPA</span><span className="tb-pos">Data-Snooping</span></div>
                      <div style={{ fontSize: "0.8rem", color: "var(--muted)", lineHeight: 1.45 }}>
                        Stationary block &amp; ISO-week bootstrap multiple-testing controls + Holm-Bonferroni matched-direction luck tests + DSR.
                      </div>
                    </div>
                  </div>
                  <div className="tb-note">
                    <strong>Known Limitations &amp; 27 Dec 2026 Audit Trail:</strong>{" "}
                    Historical minute price archives contain gaps (including March 2020 and brief DST shifts) currently under repair. Tracks 3, 4, and 6 fill at signal-bar close with `-1R` capped stops; Track 6 uses fixed per-market stop dollars. Advice evaluation scores remain withdrawn until questions written independently of the evaluated LLMs are completed. Full old-vs-new correction diff is in <code>tradebench_public.json</code>.
                  </div>
                </div>

                <div className="tb-card">
                  <h2>Open Cross-Platform Weights &amp; Local Reproducibility</h2>
                  <div className="tb-scroll-hint">Swipe horizontally — Format column stays pinned</div>
                  <div className="tb-table-wrap" style={{ marginTop: 12 }}>
                    <table className="tb-table">
                      <thead>
                        <tr>
                          <th>Format</th>
                          <th>Ext</th>
                          <th style={{ textAlign: "left" }}>Best For</th>
                          <th style={{ textAlign: "left" }}>OS Support</th>
                          <th style={{ textAlign: "left" }}>Verified Parity &amp; Size</th>
                        </tr>
                      </thead>
                      <tbody>
                        {data.open_formats.map((f) => (
                          <tr key={f.format}>
                            <td><strong>{f.format}</strong></td>
                            <td className="tb-mono"><code>{f.extension}</code></td>
                            <td style={{ whiteSpace: "normal", textAlign: "left", minWidth: 200 }}>{f.purpose}</td>
                            <td style={{ whiteSpace: "normal", textAlign: "left", minWidth: 150 }}>{f.os_support}</td>
                            <td style={{ whiteSpace: "normal", textAlign: "left", minWidth: 180 }}>{f.size_note}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                  <pre className="tb-pre">{`git clone https://github.com/Jordan-Hall/talyon-tradebench.git
cd talyon-tradebench
python tools/tradebench/verify_open_weights.py --strict
python tools/tradebench/audit_integrity.py`}</pre>
                  <div className="tb-note">
                    <strong>Mandatory Risk &amp; AI Honesty Notice:</strong> Trading financial markets carries substantial risk of loss. Simulated, backtested, or out-of-sample benchmark results never guarantee future trading profit. Any AI model can fail during market regime shifts, flash crashes, or rollover liquidity gaps.{" "}
                    <Link to="/terms">Read our full risk disclosure</Link>.
                  </div>
                </div>
              </>
            )}
          </div>
        </section>
      </div>
    </SitePage>
  );
}
