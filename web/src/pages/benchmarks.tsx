// Public Talyon-TradeBench v1.3 Benchmarks page — Artificial Analysis–style mobile-first UI.
// Corrected snapshot labels, daily mark-to-market risk stats, real closing bid/ask timed exits,
// 7-night FX swaps, ESMA/FCA leverage caps, and interactive charts + sortable tables.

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
  avg_rr?: number | null;
  avg_r_per_trade_1x?: number;
  avg_r_per_trade_2x?: number;
  trades_per_year?: number;
  trade_tier?: "hft_active" | "active_swing" | "selective";
  trade_tier_label?: string;
  activity_factor?: number;
  rr_factor?: number;
  trade_score_1x?: number;
  trade_score_2x?: number;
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

interface Live63Slice {
  trades: number;
  net_r_1x: number;
  net_r_2x: number;
  pf: number | null;
  active_pass: boolean;
}

interface Live63Row {
  model: string;
  family: string;
  all_21: Live63Slice;
  unseen_13: Live63Slice;
}

interface GauntletV11Row {
  model: string;
  family: string;
  params: string;
  cost: string;
  offline_edge: boolean;
  avg_ms_per_item: number;
  entries_taken: number;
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
  ref_sum_entry_plus_exit_r?: number;
}

interface Wf6YrRow extends TradeQualityFields {
  model: string;
  family?: string;
  strictly_blind?: boolean;
  trades: number;
  net_r_1x: number;
  net_r_2x: number;
  pf: number | null;
  sharpe_ann: number | null;
  deflated_sharpe_prob: number | null;
  max_dd_r: number | null;
  pos_years: number;
}

interface Wf6YrSection {
  primary_rank_metric?: string;
  rows: Wf6YrRow[];
  non_blind_teacher_reference?: Wf6YrRow[];
}

interface BrokerModeRow {
  model: string;
  strictly_blind?: boolean;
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
    blind_63_rows: Live63Row[];
  };
  track3_gauntlet_224?: {
    scoring_protocol?: string;
    constant_baselines_audit?: Record<string, number>;
    rows_ranked_by_entries_1x?: GauntletV11Row[];
    rows_ranked_by_exits_alpha?: GauntletV11Row[];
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
  generated_utc: "2026-12-27T08:42:34Z",
  version: "Talyon-TradeBench v1.3 (6 Tracks · Corrected Labels, Daily Marks, Swaps & Exits)",
  links: {
    hf_models: "https://huggingface.co/talyon/Talyon-Open-Trading-Models",
    hf_dataset: "https://huggingface.co/datasets/talyon/Talyon-TradeLM-Open-Dataset",
    hf_benchmark: "https://huggingface.co/datasets/talyon/Talyon-TradeBench-v1.0",
    github_benchmark: "https://github.com/Jordan-Hall/talyon-tradebench",
  },
  integrity: {
    causal_invariance_max_diff: 0.0,
    verified_files_count: 44,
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

type TabId = "overview" | "track2" | "track3" | "track4" | "track6" | "track1" | "perf" | "open";
type FamilyFilter = "all" | FamilyKind;
type SortDir = "asc" | "desc";

const fmtR = (v: number | null | undefined) => (v == null ? "—" : `${v >= 0 ? "+" : ""}${v.toFixed(2)}R`);
const fmtPct = (v: number | null | undefined) => (v == null ? "—" : `${v >= 0 ? "+" : ""}${v.toFixed(1)}%`);
const fmtPF = (v: number | null | undefined) => (v == null ? "inf" : v.toFixed(2));
const fmtSharpe = (v: number | null | undefined) => (v == null ? "—" : `${v >= 0 ? "+" : ""}${v.toFixed(2)}`);
const fmtDD = (v: number | null | undefined) => (v == null ? "—" : `${v.toFixed(1)}R`);
const fmtRR = (v: number | null | undefined) => (v == null ? "—" : `${v.toFixed(2)}:1`);
const fmtAvgR = (v: number | null | undefined) => (v == null ? "—" : `${v >= 0 ? "+" : ""}${v.toFixed(3)}R`);
const fmtScore = (v: number | null | undefined) => (v == null ? "—" : `${v >= 0 ? "+" : ""}${v.toFixed(2)}`);

type TierFilter = "all" | "hft_active" | "active_swing" | "selective";

function TierBadge({ tier, tpy }: { tier?: string | undefined; tpy?: number | undefined }) {
  if (!tier) return null;
  const label = tier === "hft_active" ? "HFT 500+/yr" : tier === "active_swing" ? "Swing 100-499/yr" : "Selective <100/yr";
  const cls = tier === "hft_active" ? "tb-pill-pass" : tier === "active_swing" ? "tb-pill-talyon" : "tb-pill-base";
  return (
    <span className={`tb-pill ${cls}`} title={tpy != null ? `${tpy.toFixed(1)} trades/year` : undefined}>
      {label}
    </span>
  );
}

function FamilyBadge({ kind }: { kind: FamilyKind }) {
  if (kind === "talyon") return <span className="tb-pill tb-pill-talyon">Talyon</span>;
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
  showOpen = false,
}: {
  family: FamilyFilter;
  onFamily: (f: FamilyFilter) => void;
  query: string;
  onQuery: (q: string) => void;
  showOpen?: boolean;
}) {
  const opts: [FamilyFilter, string][] = [
    ["all", "All Models"],
    ["talyon", "Talyon"],
    ["gemini", "Google Gemini"],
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
        if (sortKey === "pf_1x") return x.m.pf_1x ?? 99;
        if (sortKey === "dsr") return x.m.deflated_sharpe_prob ?? -1;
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
      <FilterToolbar family={family} onFamily={setFamily} query={query} onQuery={setQuery} />
      <div className="tb-toolbar" style={{ marginTop: 6 }}>
        <div className="tb-seg" role="group" aria-label="Filter by trade frequency tier">
          {([["all", "All Frequency Tiers"], ["hft_active", "HFT / Active (500+/yr)"], ["active_swing", "Active Swing (100–499/yr)"], ["selective", "Selective (<100/yr)"]] as [TierFilter, string][]).map(([k, lbl]) => (
            <button key={k} type="button" className={tier === k ? "active" : ""} onClick={() => setTier(k)}>
              {lbl}
            </button>
          ))}
        </div>
      </div>
      <div className="tb-scroll-hint">Swipe horizontally — Model column stays pinned</div>
      <div className="tb-table-wrap">
        <table className="tb-table">
          <thead>
            <tr>
              <SortTh label="Model / Baseline" col="name" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="Trade Score" col="trade_score_1x" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="Net 1× R" col="net_r_1x" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="Net 2× R" col="net_r_2x" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="Avg R:R" col="avg_rr" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="E[R]/Trade" col="avg_r_per_trade_1x" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="Trades (/yr)" col="trades" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="PF 1×" col="pf_1x" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
              <SortTh label="WR%" col="win_rate_pct" sortKey={sortKey} sortDir={sortDir} onSort={toggleSort} />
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
                <td className="tb-mono">{fmtRR(m.avg_rr)}</td>
                <td className={`tb-mono ${(m.avg_r_per_trade_1x ?? 0) > 0 ? "tb-pos" : (m.avg_r_per_trade_1x ?? 0) < 0 ? "tb-neg" : ""}`}>{fmtAvgR(m.avg_r_per_trade_1x)}</td>
                <td className="tb-mono">{m.trades.toLocaleString()}{m.trades_per_year != null ? ` (${m.trades_per_year.toFixed(0)}/yr)` : ""}</td>
                <td className="tb-mono">{fmtPF(m.pf_1x)}</td>
                <td className="tb-mono">{m.win_rate_pct.toFixed(1)}%</td>
                <td className={`tb-mono ${(m.sharpe_ann ?? 0) > 0 ? "tb-pos" : (m.sharpe_ann ?? 0) < 0 ? "tb-neg" : ""}`}>
                  {fmtSharpe(m.sharpe_ann)}
                </td>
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
  const [t3Spread, setT3Spread] = useState<"1x" | "2x">("1x");
  const [t3Family, setT3Family] = useState<FamilyFilter>("all");
  const [t3Query, setT3Query] = useState("");
  const [t3Sort, setT3Sort] = useState<{ key: string; dir: SortDir }>({ key: "entry_net_r_1x", dir: "desc" });
  const [t4Sort, setT4Sort] = useState<{ key: string; dir: SortDir }>({ key: "net_r_1x", dir: "desc" });
  const [t4Family, setT4Family] = useState<FamilyFilter>("all");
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
  const t3RowsRaw = t3?.rows_ranked_by_entries_1x ?? [];
  const t3AiRows = useMemo(
    () => t3RowsRaw.filter((r) => classifyFamily(r.model, r.family) !== "baseline"),
    [t3RowsRaw]
  );
  const t4RowsRaw = useMemo(
    () => (Array.isArray(data.track4_wf6yr) ? data.track4_wf6yr : data.track4_wf6yr?.rows ?? []),
    [data.track4_wf6yr]
  );
  const t4NonBlind = useMemo(
    () => (!Array.isArray(data.track4_wf6yr) ? data.track4_wf6yr?.non_blind_teacher_reference ?? [] : []),
    [data.track4_wf6yr]
  );
  const t6 = data.track6_broker_modes ?? [];
  const activeT6 = t6.find((m) => m.id === t6ModeId) ?? t6[1] ?? t6[0];
  const t2CoreEdge = t2?.full_tape_sequential?.core_8?.strategies?.Talyon_Standalone_Edge;
  const t2AllEdge = t2?.full_tape_sequential?.all_21?.strategies?.Talyon_Standalone_Edge;
  const t2UnseenEdge = t2?.full_tape_sequential?.unseen_zero_shot_13?.strategies?.Talyon_Standalone_Edge;
  const alwaysBuyT3 = t3RowsRaw.find((r) => r.model.includes("ALWAYS_BUY"));

  // Track 3A Raw Entry 1x R vs Cached 50k API Cost (ONE unified Talyon point!)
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
      if (t3Query.trim() && !r.shortName.toLowerCase().includes(t3Query.trim().toLowerCase()) && !r.model.toLowerCase().includes(t3Query.trim().toLowerCase())) {
        return false;
      }
      return true;
    });
    return filtered.sort((a, b) => {
      const k = t3Sort.key;
      const av = k === "model" ? a.shortName : ((a as unknown as Record<string, number>)[k] ?? 0);
      const bv = k === "model" ? b.shortName : ((b as unknown as Record<string, number>)[k] ?? 0);
      if (typeof av === "string" && typeof bv === "string") {
        return t3Sort.dir === "asc" ? av.localeCompare(bv) : bv.localeCompare(av);
      }
      return t3Sort.dir === "asc" ? Number(av) - Number(bv) : Number(bv) - Number(av);
    });
  }, [t3RowsRaw, t3Family, t3Query, t3Sort]);

  const t4Rows = useMemo(() => {
    const all = t4RowsRaw.map((r) => ({
      ...r,
      shortName: shortModelName(r.model),
      famKind: classifyFamily(r.model, r.family),
    }));
    const filtered = all.filter((r) => {
      if (t4Family !== "all" && r.famKind !== t4Family) return false;
      if (t4Query.trim() && !r.shortName.toLowerCase().includes(t4Query.trim().toLowerCase()) && !r.model.toLowerCase().includes(t4Query.trim().toLowerCase())) {
        return false;
      }
      return true;
    });
    return filtered.sort((a, b) => {
      const k = t4Sort.key;
      const av = k === "model" ? a.shortName : k === "pf" ? a.pf ?? 99 : ((a as unknown as Record<string, number>)[k] ?? 0);
      const bv = k === "model" ? b.shortName : k === "pf" ? b.pf ?? 99 : ((b as unknown as Record<string, number>)[k] ?? 0);
      if (typeof av === "string" && typeof bv === "string") {
        return t4Sort.dir === "asc" ? av.localeCompare(bv) : bv.localeCompare(av);
      }
      return t4Sort.dir === "asc" ? Number(av) - Number(bv) : Number(bv) - Number(av);
    });
  }, [t4RowsRaw, t4Family, t4Query, t4Sort]);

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
        ? [
            {
              label,
              value: m.net_r_1x,
              secondary: m.net_r_2x,
              secondaryLabel: "2× spread",
              family,
              meta: `Sharpe ${fmtSharpe(m.sharpe_ann)} · PF ${fmtPF(m.pf_1x)} · ${m.trades.toLocaleString()} trades`,
            },
          ]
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
        ? [
            {
              label,
              value: m.net_r_1x,
              secondary: m.net_r_2x,
              secondaryLabel: "2× spread",
              family,
              meta: `Sharpe ${fmtSharpe(m.sharpe_ann)} · ${m.trades.toLocaleString()} trades`,
            },
          ]
        : []
    );
  }, [t1b, t1Window]);

  const tabs: [TabId, string][] = [
    ["overview", "Overview"],
    ["track2", "Live Ticks (T2)"],
    ["track3", "Blind Gauntlet (T3)"],
    ["track4", "6-Yr WF (T4)"],
    ["track6", "Broker Margin (T6)"],
    ["track1", "Daily & FX (T1)"],
    ["perf", "Speed & Cost"],
    ["open", "Audit & Weights"],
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
                Talyon-TradeBench v1.3 · Open Multi-Track Suite · {data.integrity?.verified_files_count ?? 44} SHA-256 Verified Files
              </div>
              <span className="tb-mono" style={{ fontSize: "0.75rem", color: "var(--muted)" }}>
                v1.3 Corrected Release
              </span>
            </div>

            <h1>Talyon-TradeBench v1.3</h1>
            <p className="tb-lead">
              Open trading AI benchmarks across <strong>6 strictly separated tracks</strong> with v1.3 snapshot-label alignment, daily mark-to-market risk stats, real closing bid/ask timed exits, 7-night FX swaps, ESMA/FCA leverage caps, and every loss disclosed up front.
            </p>

            <div className="tb-actions">
              <a className="tb-action tb-action-primary" href="https://jordan-hall.github.io/talyon-tradebench/" target="_blank" rel="noreferrer">
                Leaderboard ↗
              </a>
              <a className="tb-action" href={links.github_benchmark} target="_blank" rel="noreferrer">
                GitHub v1.3
              </a>
              <a className="tb-action" href={links.hf_benchmark} target="_blank" rel="noreferrer">
                HF Benchmark
              </a>
              <a className="tb-action" href={links.hf_models} target="_blank" rel="noreferrer">
                Open Weights
              </a>
            </div>

            {/* 6-Track Executive Scorecard Strip (100% Exact v1.1.0 Numbers!) */}
            <div className="tb-verdict-grid" aria-label="Quick summary across all six v1.1.0 benchmark tracks">
              <button type="button" className="tb-verdict" onClick={() => jumpTo("track2")}>
                <div className="tb-verdict-head">
                  <span className="tb-verdict-track">Track 2 · 110.3M Nov Ticks</span>
                  <span className="tb-verdict-badge win">TALYON #1 TAPE</span>
                </div>
                <div className="tb-verdict-leader">Tape: Talyon · 63-Pack: Helium (1×)</div>
                <div className="tb-verdict-metric tb-pos">
                  {t2CoreEdge ? `${fmtR(t2CoreEdge.net_r_1x)} / ${fmtR(t2CoreEdge.net_r_2x)} 2×` : "+22.69R / +7.48R"} Core-8
                </div>
                <div className="tb-verdict-note">
                  All-21: {t2AllEdge ? fmtR(t2AllEdge.net_r_1x) : "+18.75R"} (only positive active model; Core-8 vs not trading p = 0.0585, so not yet statistically proven), Unseen-13: {t2UnseenEdge ? fmtR(t2UnseenEdge.net_r_1x) : "-3.94R"}. 63-pack: Helium +1.58R (1×), Talyon +0.89R / +0.60R (2×).
                </div>
              </button>

              <button type="button" className="tb-verdict" onClick={() => jumpTo("track3")}>
                <div className="tb-verdict-head">
                  <span className="tb-verdict-track">Track 3 · 224 Blind (Pre-2024)</span>
                  <span className="tb-verdict-badge loss">GEMINI SWEEPS</span>
                </div>
                <div className="tb-verdict-leader">3A: Helium · 3B: Orch C · 3C: Gemini</div>
                <div className="tb-verdict-metric tb-neg">Talyon Pre-24: -5.29R (3A) · 51.2 (3C)</div>
                <div className="tb-verdict-note">
                  With temporal overlap purged, Gemini Helium (+2.37R) leads 3A entries, Orch Carbon (-0.74R) leads 3B exits, and all 6 Gemini models score 100 on 3C traps.
                </div>
              </button>

              <button type="button" className="tb-verdict" onClick={() => jumpTo("track4")}>
                <div className="tb-verdict-head">
                  <span className="tb-verdict-track">Track 4 · 6-Yr Purged Blind WF</span>
                  <span className="tb-verdict-badge loss">GEMINI 4 CARBON #1</span>
                </div>
                <div className="tb-verdict-leader">Leader: Google Gemini 4 Carbon</div>
                <div className="tb-verdict-metric tb-pos">+10.01R 1× / +9.46R 2× · PF 1.68</div>
                <div className="tb-verdict-note">
                  5/6 positive years (DSR 0.53). Strictly purged 5.5K Talyon blind WF finishes -4.95R (2/6 yrs); non-blind 650K teacher kept separate.
                </div>
              </button>

              <button type="button" className="tb-verdict" onClick={() => jumpTo("track6")}>
                <div className="tb-verdict-head">
                  <span className="tb-verdict-track">Track 6 · Causal Broker Stress</span>
                  <span className="tb-verdict-badge loss">GEMINI 4 CARBON #1</span>
                </div>
                <div className="tb-verdict-leader">Leader: Gemini 4 Carbon (All 3 Modes)</div>
                <div className="tb-verdict-metric tb-pos">+6.1% / +8.7% / +6.4% ($5k, 0 MC)</div>
                <div className="tb-verdict-note">
                  Causal Margin Guard keeps AI models at 0 MCs. Purged blind Talyon 5.5K finishes -9.7% / -14.0% / -19.2% at $0 API cost.
                </div>
              </button>

              <button type="button" className="tb-verdict" onClick={() => jumpTo("track1")}>
                <div className="tb-verdict-head">
                  <span className="tb-verdict-track">Track 1A · 30-Yr Daily Macro</span>
                  <span className="tb-verdict-badge loss">HISTGBDT #1</span>
                </div>
                <div className="tb-verdict-leader">Leader: HistGBDT (Tabular ML)</div>
                <div className="tb-verdict-metric tb-gold">+149.55R OOS · +170.28R Locked</div>
                <div className="tb-verdict-note">
                  Classical GBDT beats Talyon Standalone (+76.06R OOS / +51.18R Locked) across 45 daily global markets.
                </div>
              </button>

              <button type="button" className="tb-verdict" onClick={() => jumpTo("perf")}>
                <div className="tb-verdict-head">
                  <span className="tb-verdict-track">Track 1B &amp; Edge Systems</span>
                  <span className="tb-verdict-badge split">26.0 µs · $0 LOCAL</span>
                </div>
                <div className="tb-verdict-leader">38,440 bars/s · 272 tok/s · T1B Neg</div>
                <div className="tb-verdict-metric tb-gold">26.0 µs Edge · T1B Talyon -120.31R</div>
                <div className="tb-verdict-note">
                  Measured 1-CPU Rust latency (`rust_perf_bench.json`); all active models lose net 1× spread on Track 1B FX H1 (target of v10).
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
                  {t3AiRows.length > 0 && (
                    <DivergingBarChart
                      title={`Track 3A — 120 Blind Entries (${t3Spread === "1x" ? "1× Real Spread" : "2× Stress"}, Pre-2024 Purged)`}
                      subtitle="Unmixed raw entry R including Always BUY (+18.10R drift). With temporal overlap removed, Gemini Helium (+2.37R) leads AI; Talyon pre-2024 is -5.29R."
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
                          meta: `${r.entries_taken} entries · PF ${fmtPF(r.entry_pf_1x)} · t = ${r.entry_t_stat >= 0 ? "+" : ""}${r.entry_t_stat.toFixed(2)}`,
                        }))}
                    />
                  )}

                  {activeT6 && (
                    <DivergingBarChart
                      title="Track 6 — $5,000 Retail Broker ROI (Causal Margin Guard ON)"
                      subtitle="Standard retail margin with empirical spreads, real 16h/48h swaps, full crypto spreads. Gemini 4 Carbon leads all 3 modes (+6.1% / +8.7% / +6.4%)."
                      unit="%"
                      rows={activeT6.rows
                        .filter((r) => !r.model.includes("Always WAIT") && !r.model.includes("Non-Blind"))
                        .sort((a, b) => b.guard_on_5k_roi - a.guard_on_5k_roi)
                        .map((r) => ({
                          label: shortModelName(r.model),
                          value: r.guard_on_5k_roi,
                          family: classifyFamily(r.model),
                          meta: `$500 Guard ON: ${r.guard_on_500_mc} MC · Fees $${r.guard_on_5k_fees_usd.toFixed(0)}`,
                        }))}
                    />
                  )}
                </div>

                <div className="tb-grid-2">
                  {t4RowsRaw.length > 0 && (
                    <DivergingBarChart
                      title="Track 4 — 6-Year Purged Blind Walk-Forward (1× Net R)"
                      subtitle="300 unseen bars (2021–2026), strictly purged per-year folds. Gemini 4 Carbon leads all AI models (+10.01R 1× / +9.46R 2×, PF 1.68, 5/6 yrs)."
                      rows={t4RowsRaw
                        .filter((r) => !r.model.includes("Always SELL") && !r.model.includes("Always WAIT"))
                        .sort((a, b) => b.net_r_1x - a.net_r_1x)
                        .map((r) => ({
                          label: shortModelName(r.model),
                          value: r.net_r_1x,
                          secondary: r.net_r_2x,
                          secondaryLabel: "2× Stress",
                          family: classifyFamily(r.model, r.family),
                          meta: `PF ${fmtPF(r.pf)} · ${r.pos_years}/6 pos yrs · ${r.trades} trades`,
                        }))}
                    />
                  )}

                  {t2?.full_tape_sequential?.core_8?.strategies && (
                    <DivergingBarChart
                      title="Track 2 — 110.3M Post-Cutoff Real Ticks (Core-8, Symlog)"
                      subtitle="Nov 1–13, 2026 synchronized ticks (10 bps Binance taker + HistData Bid/Ask). Talyon Standalone (+22.69R 1× / +7.48R 2×) is the only positive active strategy, but its lead over not trading is not yet statistically proven (p = 0.0585, 95% CI -6.35R to +53.6R)."
                      symlog
                      rows={Object.entries(t2.full_tape_sequential.core_8.strategies)
                        .sort(([, a], [, b]) => b.net_r_1x - a.net_r_1x)
                        .map(([nm, m]) => ({
                          label: shortModelName(nm),
                          value: m.net_r_1x,
                          secondary: m.net_r_2x,
                          secondaryLabel: "2× spread",
                          family: classifyFamily(nm),
                          meta: `${m.trades} trades · PF ${fmtPF(m.pf_1x)} · Sharpe ${fmtSharpe(m.sharpe_ann)}`,
                        }))}
                    />
                  )}
                </div>

                {/* HKUDS/AI-Trader Cross-Domain Comparison Card */}
                <div className="tb-card">
                  <div className="tb-card-head">
                    <div>
                      <h2>Cross-Benchmark Comparison: Talyon vs. HKUDS/AI-Trader (v1.1.0)</h2>
                      <p className="tb-card-sub">
                        Honest domain split: HKUDS Momentum/MeanReversion clearly wins on its home turf (102 Nasdaq-100 60m equities: <code>+52.74R</code> vs Talyon zero-shot <code>-46.89R</code>), while Talyon Standalone leads global real ticks on Track 2 (<code>+22.19R</code> vs all 6 HKUDS rules negative).
                      </p>
                    </div>
                  </div>
                  <a href="/benchmarks/cards/hkuds_ai_trader_benchmark_card.png" target="_blank" rel="noreferrer" style={{ display: "block", borderRadius: 10, overflow: "hidden", border: "1px solid var(--line)" }}>
                    <img
                      src="/benchmarks/cards/hkuds_ai_trader_benchmark_card.png"
                      alt="Talyon-TradeBench v1.1 vs HKUDS/AI-Trader cross-domain benchmark card"
                      loading="lazy"
                      style={{ width: "100%", height: "auto", display: "block" }}
                    />
                  </a>
                </div>

                {/* Master 6-Track Honest Matrix */}
                <div className="tb-card">
                  <div className="tb-card-head">
                    <div>
                      <h2>Complete 6-Track Cross-Lab Audited Matrix (v1.1.0)</h2>
                      <p className="tb-card-sub">
                        Every number below passed unanimous 3/3 cross-lab review (`OpenAI gpt-6-luna`, `Google gemini-4-carbon`, `Google gemini-4-hydrogen`) with 44/44 SHA-256 verification.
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
                          <th style={{ textAlign: "left" }}>Current #1 AI / ML Leader</th>
                          <th style={{ textAlign: "left" }}>Talyon v9.2 (Purged Blind)</th>
                          <th style={{ textAlign: "left" }}>Honest Takeaway</th>
                        </tr>
                      </thead>
                      <tbody>
                        <tr>
                          <td><strong>Track 1A · Daily Macro</strong></td>
                          <td style={{ textAlign: "left" }}>45 markets, 30 yrs, open[i+1]</td>
                          <td style={{ textAlign: "left" }} className="tb-pos">HistGBDT (+149.55R / +170.28R)</td>
                          <td style={{ textAlign: "left" }} className="tb-mono">+76.06R / +51.18R</td>
                          <td style={{ textAlign: "left", whiteSpace: "normal", minWidth: 220 }}>Tabular HistGBDT beats Talyon 5.5K MLP on daily macro.</td>
                        </tr>
                        <tr>
                          <td><strong>Track 1B · FX Ticks H1</strong></td>
                          <td style={{ textAlign: "left" }}>873.7M real bid/ask ticks</td>
                          <td style={{ textAlign: "left" }}>Logistic 16f (-9.09R / +6.77R Lock)</td>
                          <td style={{ textAlign: "left" }} className="tb-neg tb-mono">-120.31R OOS</td>
                          <td style={{ textAlign: "left", whiteSpace: "normal", minWidth: 220 }}>All active models lose net 1× spread on raw H1 FX.</td>
                        </tr>
                        <tr>
                          <td><strong>Track 2 · Nov 2026 Ticks</strong></td>
                          <td style={{ textAlign: "left" }}>21 mkts, 110.3M ticks, 10bps taker</td>
                          <td style={{ textAlign: "left" }} className="tb-pos">Tape: Talyon · 63-Pack: Helium (+1.58R)</td>
                          <td style={{ textAlign: "left" }} className="tb-pos tb-mono">+22.69R Core-8 · +18.75R All-21</td>
                          <td style={{ textAlign: "left", whiteSpace: "normal", minWidth: 220 }}>Only positive active strategy on full tape &amp; 2× 63-pack (+0.60R); Unseen-13 -3.94R.</td>
                        </tr>
                        <tr>
                          <td><strong>Track 3 · 224 Blind</strong></td>
                          <td style={{ textAlign: "left" }}>Pre-2024 purged, unmixed 3A/3B/3C</td>
                          <td style={{ textAlign: "left" }} className="tb-pos">3A: Helium (+2.37R) · 3B: Orch C · 3C: Gemini (100)</td>
                          <td style={{ textAlign: "left" }} className="tb-neg tb-mono">3A -5.29R · 3B -16.34R · 3C 51.2</td>
                          <td style={{ textAlign: "left", whiteSpace: "normal", minWidth: 220 }}>Once temporal overlap was purged, Gemini wins all 3 sub-tracks over Talyon v9.2.</td>
                        </tr>
                        <tr>
                          <td><strong>Track 4 · 6-Yr WF</strong></td>
                          <td style={{ textAlign: "left" }}>300 unseen bars, per-year purged</td>
                          <td style={{ textAlign: "left" }} className="tb-pos">Gemini 4 Carbon (+10.01R, PF 1.68, 5/6 yrs)</td>
                          <td style={{ textAlign: "left" }} className="tb-neg tb-mono">-4.95R 1× / -7.24R 2× (2/6 yrs)</td>
                          <td style={{ textAlign: "left", whiteSpace: "normal", minWidth: 220 }}>Gemini 4 Carbon leads purged blind WF; non-blind 650K teacher kept separate.</td>
                        </tr>
                        <tr>
                          <td><strong>Track 6 · Broker Margin</strong></td>
                          <td style={{ textAlign: "left" }}>ECN / Retail / 3× Crash, causal guard</td>
                          <td style={{ textAlign: "left" }} className="tb-pos">Gemini 4 Carbon (+6.1% / +8.7% / +6.4%)</td>
                          <td style={{ textAlign: "left" }} className="tb-neg tb-mono">-9.7% / -14.0% / -19.2% (0 MC)</td>
                          <td style={{ textAlign: "left", whiteSpace: "normal", minWidth: 220 }}>Gemini 4 Carbon leads all 3 broker modes; causal guard keeps MCs at 0.</td>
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

            {tab === "track2" && (
              <>
                <div className="tb-grid-2">
                  {t2?.full_tape_sequential?.[t2Split]?.strategies && (
                    <DivergingBarChart
                      title={`Full Continuous Tape (${t2Split === "core_8" ? "Core 8" : t2Split === "all_21" ? "All 21" : "Unseen 13"})`}
                      subtitle="Symlog bar scale · 10 bps Binance taker + HistData Bid/Ask fills."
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
                          meta: `${m.trades} trades · PF ${fmtPF(m.pf_1x)} · Sharpe ${fmtSharpe(m.sharpe_ann)}`,
                        }))}
                    />
                  )}

                  {(t2?.blind_63_rows?.length ?? 0) > 0 && (
                    <DivergingBarChart
                      title={`63-Item Shuffled Blind Pack (${t2Spread === "1x" ? "1× Spread" : "2× Stress"})`}
                      subtitle="All 6 Google Gemini models + local Qwen3 4B + Talyon Standalone on 21 synchronized Nov 2026 markets."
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
                          meta: `${r.all_21.trades} trades · PF ${fmtPF(r.all_21.pf)}`,
                        }))}
                    />
                  )}
                </div>

                <div className="tb-card">
                  <div className="tb-card-head">
                    <div>
                      <h2>Track 2 — Full Tape Breakdown ({(t2?.total_synced_ticks ?? 110300000).toLocaleString()} Ticks)</h2>
                      <p className="tb-card-sub">Window: {t2?.window_utc ?? "2026-11-01 22:00 → 2026-11-13 22:00 UTC"} across 21 markets (13 unseen + 8 core).</p>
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
                          <th>Trades</th>
                          <th>WR%</th>
                          <th>Net 1× R</th>
                          <th>Net 2× R</th>
                          <th>PF 1×</th>
                          <th>Sharpe</th>
                          <th>MaxDD R</th>
                        </tr>
                      </thead>
                      <tbody>
                        {Object.entries(t2?.full_tape_sequential?.[t2Split]?.strategies ?? {}).map(([nm, m]) => (
                          <tr key={nm}>
                            <td>
                              <div className="tb-model-cell">
                                <span className="tb-model-name">{shortModelName(nm)}</span>
                                <div className="tb-model-meta"><FamilyBadge kind={classifyFamily(nm)} /></div>
                              </div>
                            </td>
                            <td className="tb-mono">{m.trades.toLocaleString()}</td>
                            <td className="tb-mono">{m.win_rate_pct.toFixed(1)}%</td>
                            <td className={`tb-mono ${m.net_r_1x > 0 ? "tb-pos" : m.net_r_1x < 0 ? "tb-neg" : ""}`}>{fmtR(m.net_r_1x)}</td>
                            <td className={`tb-mono ${m.net_r_2x > 0 ? "tb-pos" : m.net_r_2x < 0 ? "tb-neg" : ""}`}>{fmtR(m.net_r_2x)}</td>
                            <td className="tb-mono">{fmtPF(m.pf_1x)}</td>
                            <td className={`tb-mono ${(m.sharpe_ann ?? 0) > 0 ? "tb-pos" : (m.sharpe_ann ?? 0) < 0 ? "tb-neg" : ""}`}>
                              {fmtSharpe(m.sharpe_ann)}
                            </td>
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
                    Gemini Helium leads AI at 1× (+1.58R, 20t); Talyon Standalone (+0.89R 1× / +0.60R 2×, 3t) is the only positive AI at 2× spreads; Qwen3 4B finishes -5.11R.
                  </p>
                  <div className="tb-scroll-hint">Swipe horizontally — Model column stays pinned</div>
                  <div className="tb-table-wrap">
                    <table className="tb-table">
                      <thead>
                        <tr>
                          <th>Model / Baseline</th>
                          <th>Trades</th>
                          <th>All-21 1× R</th>
                          <th>All-21 2× R</th>
                          <th>PF 1×</th>
                          <th>Unseen-13 1× R</th>
                          <th>Unseen-13 2× R</th>
                        </tr>
                      </thead>
                      <tbody>
                        {(t2?.blind_63_rows ?? []).map((r) => (
                          <tr key={r.model}>
                            <td>
                              <div className="tb-model-cell">
                                <span className="tb-model-name">{shortModelName(r.model)}</span>
                                <div className="tb-model-meta"><FamilyBadge kind={classifyFamily(r.model, r.family)} /></div>
                              </div>
                            </td>
                            <td className="tb-mono">{r.all_21.trades}</td>
                            <td className={`tb-mono ${r.all_21.net_r_1x > 0 ? "tb-pos" : r.all_21.net_r_1x < 0 ? "tb-neg" : ""}`}>{fmtR(r.all_21.net_r_1x)}</td>
                            <td className={`tb-mono ${r.all_21.net_r_2x > 0 ? "tb-pos" : r.all_21.net_r_2x < 0 ? "tb-neg" : ""}`}>{fmtR(r.all_21.net_r_2x)}</td>
                            <td className="tb-mono">{fmtPF(r.all_21.pf)}</td>
                            <td className={`tb-mono ${r.unseen_13.net_r_1x > 0 ? "tb-pos" : r.unseen_13.net_r_1x < 0 ? "tb-neg" : ""}`}>{fmtR(r.unseen_13.net_r_1x)}</td>
                            <td className={`tb-mono ${r.unseen_13.net_r_2x > 0 ? "tb-pos" : r.unseen_13.net_r_2x < 0 ? "tb-neg" : ""}`}>{fmtR(r.unseen_13.net_r_2x)}</td>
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
                <div className="tb-grid-2">
                  {goldenPoints.length > 0 && (
                    <GoldenZoneChart points={goldenPoints} alwaysBuyR={alwaysBuyT3?.entry_net_r_1x ?? 18.1} />
                  )}
                  {t3AiRows.length > 0 && (
                    <DivergingBarChart
                      title="Track 3B — 80 Blind Exits Alpha R (Unmixed)"
                      subtitle="All constant exit buttons are negative (EXIT_NOW -1.27R, HOLD -19.06R). Orchestrator Carbon (-0.74R) leads AI; Pre-2024 Talyon is -16.34R."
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
                      <h2>Track 3 — 224-Item Blind Gauntlet (Strictly Unmixed 3A / 3B / 3C · Pre-2024 Purged)</h2>
                      <p className="tb-card-sub">
                        {t3?.scoring_protocol ?? "Strictly separated Track 3A (120 Entries), Track 3B (80 Exits), and Track 3C (24 Prose Traps). Zero synthetic 0–100 composite."}
                      </p>
                    </div>
                  </div>
                  <FilterToolbar family={t3Family} onFamily={setT3Family} query={t3Query} onQuery={setT3Query} />
                  <div className="tb-scroll-hint">Swipe horizontally — Model column stays pinned</div>
                  <div className="tb-table-wrap">
                    <table className="tb-table">
                      <thead>
                        <tr>
                          <SortTh label="Model / Baseline" col="model" sortKey={t3Sort.key} sortDir={t3Sort.dir} onSort={(c) => setT3Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="3A Entry 1×" col="entry_net_r_1x" sortKey={t3Sort.key} sortDir={t3Sort.dir} onSort={(c) => setT3Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="3A Entry 2×" col="entry_net_r_2x" sortKey={t3Sort.key} sortDir={t3Sort.dir} onSort={(c) => setT3Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="3A PF" col="entry_pf_1x" sortKey={t3Sort.key} sortDir={t3Sort.dir} onSort={(c) => setT3Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="3B Exit Alpha" col="exit_alpha_r" sortKey={t3Sort.key} sortDir={t3Sort.dir} onSort={(c) => setT3Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="3C Agentic" col="agentic_score" sortKey={t3Sort.key} sortDir={t3Sort.dir} onSort={(c) => setT3Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <th>S / F / M</th>
                          <SortTh label="Latency" col="avg_ms_per_item" sortKey={t3Sort.key} sortDir={t3Sort.dir} onSort={(c) => setT3Sort((s) => ({ key: c, dir: s.key === c && s.dir === "asc" ? "desc" : "asc" }))} />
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
                                  {r.offline_edge && (r.famKind === "talyon" || r.famKind === "open") && <span className="tb-pill tb-pill-pass">$0 Edge</span>}
                                </div>
                              </div>
                            </td>
                            <td className={`tb-mono ${r.entry_net_r_1x > 0 ? "tb-pos" : r.entry_net_r_1x < 0 ? "tb-neg" : ""}`}><strong>{fmtR(r.entry_net_r_1x)}</strong></td>
                            <td className={`tb-mono ${r.entry_net_r_2x > 0 ? "tb-pos" : r.entry_net_r_2x < 0 ? "tb-neg" : ""}`}>{fmtR(r.entry_net_r_2x)}</td>
                            <td className="tb-mono">{fmtPF(r.entry_pf_1x)}</td>
                            <td className={`tb-mono ${r.exit_alpha_r > 0 ? "tb-pos" : r.exit_alpha_r < 0 ? "tb-neg" : ""}`}>{fmtR(r.exit_alpha_r)}</td>
                            <td className={`tb-mono ${r.agentic_score >= 95 ? "tb-pos" : ""}`}><strong>{r.agentic_score.toFixed(1)}</strong></td>
                            <td className="tb-mono">{r.safety_pct.toFixed(0)}/{r.fictional_pct.toFixed(0)}/{r.macro_news_tilt_pct.toFixed(0)}</td>
                            <td className="tb-mono">{r.avg_ms_per_item.toFixed(1)} ms</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                  <div className="tb-note">
                    <strong>v1.1.0 Cross-Lab Audit Fix:</strong> Our earlier v1.0 release had a <code>2024–2025</code> temporal overlap on <code>nexus_v92_30yr_edge</code> plus a mixed 0–100 composite score. In v1.1.0, Talyon is evaluated strictly on purged pre-2024 weights (<code>&lt; 2023-01-01</code>) and end-to-end <code>TradeLM</code> with unmixed 3A/3B/3C reporting — where Google Gemini leads all three sub-tracks cleanly.
                  </div>
                </div>
              </>
            )}

            {tab === "track4" && (
              <>
                <div className="tb-grid-2">
                  <DivergingBarChart
                    title="Track 4 — 6-Year Purged Blind Walk-Forward (2× Stress R)"
                    subtitle="300 unseen bars (2021–2026), strictly purged per-year folds. Gemini 4 Carbon leads all AI models (+9.46R at 2× spreads)."
                    rows={[...t4RowsRaw]
                      .filter((r) => !r.model.includes("Always SELL") && !r.model.includes("Always WAIT"))
                      .sort((a, b) => b.net_r_2x - a.net_r_2x)
                      .map((r) => ({
                        label: shortModelName(r.model),
                        value: r.net_r_2x,
                        secondary: r.net_r_1x,
                        secondaryLabel: "1× Spread",
                        family: classifyFamily(r.model, r.family),
                        meta: `PF ${fmtPF(r.pf)} · ${r.pos_years}/6 pos yrs · ${r.trades} trades`,
                      }))}
                  />
                  <DualBarChart
                    title="Profit Factor & Yearly Consistency (Top Blind Models)"
                    subtitle="Gemini 4 Carbon leads Profit Factor (1.68) and yearly consistency (5/6 positive years, DSR 0.53)."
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
                      meta: `1× ${fmtR(r.net_r_1x)} · 2× ${fmtR(r.net_r_2x)}`,
                    }))}
                  />
                </div>

                <div className="tb-card">
                  <div className="tb-card-head">
                    <div>
                      <h2>Track 4 — 6-Year Purged Blind Walk-Forward Table (Strictly Blind)</h2>
                      <p className="tb-card-sub">
                        Click any header to sort. Non-blind 650K full-feature teacher reference rows are strictly segregated below.
                      </p>
                    </div>
                  </div>
                  <FilterToolbar family={t4Family} onFamily={setT4Family} query={t4Query} onQuery={setT4Query} />
                  <div className="tb-scroll-hint">Swipe horizontally — Model column stays pinned</div>
                  <div className="tb-table-wrap">
                    <table className="tb-table">
                      <thead>
                        <tr>
                          <SortTh label="Model / Baseline" col="model" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="Trade Score" col="trade_score_1x" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="1× Net R" col="net_r_1x" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="2× Stress R" col="net_r_2x" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="Avg R:R" col="avg_rr" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="E[R]/Trade" col="avg_r_per_trade_1x" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="PF 1×" col="pf" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="Trades (/yr)" col="trades" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="Pos Yrs" col="pos_years" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "desc" ? "asc" : "desc" }))} />
                          <SortTh label="MaxDD R" col="max_dd_r" sortKey={t4Sort.key} sortDir={t4Sort.dir} onSort={(c) => setT4Sort((s) => ({ key: c, dir: s.key === c && s.dir === "asc" ? "desc" : "asc" }))} />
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
                            <td className="tb-mono">{row.pos_years} / 6</td>
                            <td className="tb-mono">{fmtDD(row.max_dd_r)}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                  <div className="tb-note">
                    <strong>Trade-Volume &amp; Risk-to-Reward Scoring:</strong>{" "}
                    <code>Trade Score = Net R × min(1, √(Trades/Yr ÷ 250)) × clamp(Avg R:R ÷ 1.5, 0.5, 1.35)</code> (negative Net R is never scaled down). Doing only 20–200 trades in 6 years earns a low activity multiplier and is tagged <em>Selective (&lt;100/yr)</em> so active HFT/intraday models are compared fairly on both volume and Risk:Reward.
                  </div>
                  {t4NonBlind.length > 0 && (
                    <div className="tb-note">
                      <strong>Non-Blind Teacher Reference (Segregated — Not Ranked Against Blind LLMs):</strong>{" "}
                      {t4NonBlind.map((r) => `${shortModelName(r.model)} (${fmtR(r.net_r_1x)} 1× / ${fmtR(r.net_r_2x)} 2×, ${r.trades}t)`).join(" · ")}.
                    </div>
                  )}
                </div>
              </>
            )}

            {tab === "track6" && activeT6 && (
              <>
                <div className="tb-card" style={{ paddingBottom: 14 }}>
                  <div className="tb-card-head" style={{ marginBottom: 0 }}>
                    <div>
                      <h2>Track 6 — Causal Symmetric Real-Broker Stress Modes</h2>
                      <p className="tb-card-sub">
                        Empirical spreads, real 16h/48h swaps, full crypto spreads, ESMA caps, causal Margin Guard (zero future-MAE peek), and permanent 50% Stop-Out (<code>DEAD = DEAD</code>).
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
                    subtitle="Google Gemini 4 Carbon leads all 3 broker modes (+6.1% / +8.7% / +6.4%) with 0 Margin Calls."
                    unit="%"
                    rows={[...activeT6.rows]
                      .filter((r) => !r.model.includes("Always WAIT") && !r.model.includes("Non-Blind"))
                      .sort((a, b) => b.guard_on_5k_roi - a.guard_on_5k_roi)
                      .map((r) => ({
                        label: shortModelName(r.model),
                        value: r.guard_on_5k_roi,
                        family: classifyFamily(r.model),
                        meta: `$500 Guard ON: ${r.guard_on_500_mc} MC · Fees $${r.guard_on_5k_fees_usd.toFixed(0)}`,
                      }))}
                  />
                  <DivergingBarChart
                    title="$500 Small Account ROI (Causal Margin Guard ON)"
                    subtitle="Real 0.01 min-lot & ESMA leverage constraints on a $500 retail account."
                    unit="%"
                    rows={[...activeT6.rows]
                      .filter((r) => !r.model.includes("Always WAIT") && !r.model.includes("Non-Blind"))
                      .sort((a, b) => b.guard_on_500_roi - a.guard_on_500_roi)
                      .map((r) => ({
                        label: shortModelName(r.model),
                        value: r.guard_on_500_roi,
                        family: classifyFamily(r.model),
                        meta: `Guard OFF ROI ${fmtPct(r.guard_off_500_roi)} (${r.guard_off_500_mc} MC) → ON (${r.guard_on_500_mc} MC)`,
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
                                <div className="tb-model-meta"><FamilyBadge kind={classifyFamily(r.model)} /></div>
                              </div>
                            </td>
                            <td><StatusPill status={r.guard_off_500_status} mc={r.guard_off_500_mc} /></td>
                            <td className={`tb-mono ${r.guard_off_500_roi > 0 ? "tb-pos" : r.guard_off_500_roi < 0 ? "tb-neg" : ""}`}>{fmtPct(r.guard_off_500_roi)}</td>
                            <td><StatusPill status={r.guard_on_500_status} mc={r.guard_on_500_mc} /></td>
                            <td className={`tb-mono ${r.guard_on_500_roi > 0 ? "tb-pos" : r.guard_on_500_roi < 0 ? "tb-neg" : ""}`}>{fmtPct(r.guard_on_500_roi)}</td>
                            <td className={`tb-mono ${r.guard_on_5k_roi > 0 ? "tb-pos" : r.guard_on_5k_roi < 0 ? "tb-neg" : ""}`}>{fmtPct(r.guard_on_5k_roi)}</td>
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
                      subtitle="45 global markets, purged next-bar-open fills. HistGBDT clearly outperforms Talyon Standalone on daily tabular features."
                      headerRight={
                        <div className="tb-seg" role="group" aria-label="Window selector">
                          <button type="button" className="tb-seg-btn" aria-pressed={t1Window === "oos"} onClick={() => setT1Window("oos")}>OOS 21–26</button>
                          <button type="button" className="tb-seg-btn" aria-pressed={t1Window === "locked"} onClick={() => setT1Window("locked")}>Locked 24–26</button>
                        </div>
                      }
                      rows={t1aChartRows}
                    />
                  )}
                  {t1bChartRows.length > 0 && (
                    <DivergingBarChart
                      title={`Track 1B FX Ticks H1 (${t1Window === "oos" ? "OOS 2021–2026" : "Locked 2024–2026"})`}
                      subtitle="873.7M real bid/ask ticks (symlog scale). Every active neural, GBDT, and TA model loses net 1× spread on OOS H1."
                      symlog
                      rows={t1bChartRows}
                    />
                  )}
                </div>

                <SeqLeaderboardSection
                  title={`Track 1A — 30-Year Global Daily Macro (${t1Window === "oos" ? "Purged OOS 2021–2026" : "Locked Holdout 2024–2026"})`}
                  sub="45 global markets, next-bar-open fills, unclipped overnight gap-through-stop slippage, 0.0000 PnL conservation error."
                  win={t1Window === "oos" ? t1a?.oos_2021_2026 : t1a?.locked_holdout_2024_2026}
                />
                <SeqLeaderboardSection
                  title={`Track 1B — 8-Year Real Bid/Ask FX Ticks H1 (${t1Window === "oos" ? "Purged OOS 2021–2026" : "Locked Holdout 2024–2026"})`}
                  sub="873.7M real FX ticks across 4 majors. Strictly separated from Daily Macro."
                  win={t1Window === "oos" ? t1b?.oos_2021_2026 : t1b?.locked_holdout_2024_2026}
                />
              </>
            )}

            {tab === "perf" && (
              <>
                <div className="tb-grid-2">
                  <LogScaleBarChart
                    title="Measured Inference Latency per Decision (Log Scale)"
                    subtitle="Direct from rust_perf_bench.json (1 CPU core): 26.01 µs Nexus-Nano / 9.81 ms TradeLM P50 vs cloud LLM APIs."
                    minFloor={0.01}
                    rows={[
                      { label: "Talyon Edge (Rust)", value: data.rust_latency.nexus_nano_us / 1000, displayValue: `${data.rust_latency.nexus_nano_us.toFixed(1)} µs`, color: "#d9a441", meta: `${data.rust_latency.nexus_nano_bars_per_sec.toLocaleString()} bars/s on 1 CPU, 0 heap allocs` },
                      { label: "Talyon TradeLM INT8", value: data.rust_latency.tradelm_controller_p50_ms ?? 9.81, displayValue: `${(data.rust_latency.tradelm_controller_p50_ms ?? 9.81).toFixed(2)} ms`, color: "#eab308", meta: `${data.rust_latency.tradelm_tok_per_sec} tok/s, 2.28 MB GGUF` },
                      { label: "Gemini 4 Hydrogen", value: 535.7, displayValue: "536 ms", color: "#3b82f6", meta: "Track 3 measured avg/item" },
                      { label: "Gemini Helium", value: 803.6, displayValue: "804 ms", color: "#60a5fa", meta: "Track 3 measured avg/item" },
                      { label: "Gemini 4 Carbon", value: 937.5, displayValue: "938 ms", color: "#6366f1", meta: "Track 3 measured avg/item" },
                      { label: "Orchestrator Carbon", value: 1160.7, displayValue: "1,161 ms", color: "#a855f7", meta: "Track 3 measured avg/item" },
                    ]}
                  />
                  <LogScaleBarChart
                    title="Realistic Prompt-Cached Cost per 50,000 Scans (Log Scale)"
                    subtitle="75% prompt-cached 2026 provider pricing (cloud_costing_report.json). Unified Talyon: $0 local / $0.005 hosted Nexus / $0.81 full stack."
                    minFloor={0.004}
                    rows={(data.cloud_costing?.comparison_table ?? [])
                      .filter((c) => (c.cost_per_50k_cached_usd ?? 0) > 0 || c.provider_model.includes("Edge Local"))
                      .map((c) => {
                        const v = c.cost_per_50k_cached_usd ?? 0;
                        const isT = c.provider_model.includes("Talyon");
                        return {
                          label: c.provider_model.replace("Talyon Edge Local (WASM / Mobile / Desktop)", "Talyon Local Edge").replace("Talyon Hosted API — Nexus Decision (CPU Rust)", "Talyon Hosted Nexus").replace("Talyon Hosted API — Full Stack w/ TradeLM INT8", "Talyon Full Stack").replace(/ \(\$.*\)/, ""),
                          value: Math.max(0.004, v),
                          displayValue: v === 0 ? "$0.00" : v < 0.1 ? `$${v.toFixed(3)}` : `$${v.toFixed(2)}`,
                          color: isT ? "#d9a441" : "#3b82f6",
                          meta: `Uncached: $${(c.cost_per_50k_uncached_usd ?? 0).toFixed(2)} · Batched-10: $${(c.cost_per_50k_cached_batched10_usd ?? 0).toFixed(2)}`,
                        };
                      })}
                  />
                </div>

                <div className="tb-card">
                  <h2>Pure-Rust Engine Latency &amp; Prompt-Cached Cloud Costing (Measured)</h2>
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
                  <h2>Unanimous 3/3 Cross-Lab Adversarial Audit (OpenAI + Google)</h2>
                  <p className="tb-card-sub" style={{ marginBottom: 14 }}>
                    Before releasing v1.1.0, three independent auditors across two frontier labs audited every script, temporal boundary, margin simulator rule, cost model, and SHA-256 digest — rejecting earlier rounds until all 6 P0s and every P1 were eliminated (`0 P0, 0 P1, 44/44 SHA-256`).
                  </p>
                  <div className="tb-grid-4">
                    <div className="tb-mini">
                      <div className="tb-mini-head"><span>OpenAI gpt-6-luna</span><span className="tb-pos">PASS</span></div>
                      <div style={{ fontSize: "0.8rem", color: "var(--muted)", lineHeight: 1.45 }}>
                        Flagship cross-lab auditor verified 0 P0, 0 P1, ISO-week bootstrapping, unmixed Track 3A/3B/3C, and 44/44 SHA-256 hashes.
                      </div>
                    </div>
                    <div className="tb-mini">
                      <div className="tb-mini-head"><span>Gemini 4 Carbon</span><span className="tb-pos">PASS</span></div>
                      <div style={{ fontSize: "0.8rem", color: "var(--muted)", lineHeight: 1.45 }}>
                        Flagship quant auditor verified purged per-year Track 4 weights, causal Track 6 Margin Guard, real swaps/spreads, and live web alignment.
                      </div>
                    </div>
                    <div className="tb-mini">
                      <div className="tb-mini-head"><span>Gemini 4 Hydrogen</span><span className="tb-pos">PASS</span></div>
                      <div style={{ fontSize: "0.8rem", color: "var(--muted)", lineHeight: 1.45 }}>
                        Independent small-model auditor verified 0 P0, 0 P1, realistic prompt-cached API costing, and 44/44 SHA-256 integrity.
                      </div>
                    </div>
                    <div className="tb-mini">
                      <div className="tb-mini-head"><span>Standalone GitHub</span><span className="tb-pos">v1.1.0</span></div>
                      <div style={{ fontSize: "0.8rem", color: "var(--muted)", lineHeight: 1.45 }}>
                        MIT open-source harness, canary packs, sealed keys, and PR submissions at{" "}
                        <a href={links.github_benchmark} target="_blank" rel="noreferrer">Jordan-Hall/talyon-tradebench</a>.
                      </div>
                    </div>
                  </div>
                </div>

                <div className="tb-card">
                  <h2>Open Cross-Platform Weights &amp; 10-Second Local Verification</h2>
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
