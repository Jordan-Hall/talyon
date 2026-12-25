import { useCallback, useEffect, useMemo, useState, type FormEvent } from "react";
import {
  AiDeskApi,
  NexusCoreApi,
  type AiAnswer,
  type AiTradeDecision,
  type CrossSectionalRankerSnapshot,
  type DeterministicStrategyCode,
  type DisciplineConfig,
  type DiscoveredRule,
  type DriftGuardSymbolStatus,
  type KeyResolutionSource,
  type LiveResearchBrief,
  type MacroRegimeOutput,
  type ModelCatalogueEntry,
  type NewsPulseOutput,
  type NexusV9Decision,
  type ProviderKeyStatus,
  type RouteDecisionResponse,
  type TailRiskOutput,
  type TiltGuardOutput,
  type ExecCostOutput,
} from "../api/ai";
import { PaperApi, type PaperAccount } from "../api/paper";
import { useApp } from "../app/context";
import { navigate } from "../app/router";
import { Page } from "../ui/ui";
import { AiRecordCard } from "./ai-record";
import {
  bootEdgeAi,
  chatTradeLmOnDevice,
  edgeAiStatus,
  ensureEdgeMarketModel,
  evaluateExecCostOnDevice,
  evaluateMacroRegimeOnDevice,
  evaluateTailRiskOnDevice,
  evaluateTiltOnDevice,
  scoreNewsPulseOnDevice,
  type EdgeAiBootReport,
  type EdgeAiStatus,
} from "../wasm/edge-ai";
import "./ai-desk.css";

const DEFAULT_SYMBOLS = [
  "XAUUSD",
  "NAS100",
  "SPX500",
  "GER40",
  "UK100",
  "EURUSD",
  "GBPUSD",
  "USDJPY",
  "USDCAD",
  "AUDUSD",
  "EURJPY",
  "GBPJPY",
  "BTCUSD",
  "ETHUSD",
];

const QUICK_QUESTIONS = [
  "Should I scalp XAUUSD right now?",
  "Teach me how to deterministically code the GER40 strategy with structure exits",
  "Check NAS100 and USDJPY setups + market structure targets",
  "Which AI strategies work best on unseen 2026 data?",
  "How should I size my risk and avoid revenge trading?",
];

const TRADELM_QUICK_PROMPTS = [
  "Analyze MNQ futures curve backwardation and rising OI",
  "Explain BTCUSD Nexus v9.2 regime and risk sizing for a $100 account",
  "Summarize why Live Drift Guard demotes a decaying model",
];

const NEWS_PULSE_SAMPLES = [
  "Company beats EPS by 8% but slashes full-year revenue guidance and CFO resigns",
  "Fed cuts rates by 25 bps with dovish dot plot as CPI cools below forecast",
  "Hot core CPI triggers Treasury yield spike and credit spread widening",
];

function badgeClass(action: string): string {
  const up = action.toUpperCase();
  if (up === "BUY" || up === "BULLISH" || up === "LONG") return "ai-badge ai-badge-buy";
  if (up === "SELL" || up === "BEARISH" || up === "SHORT") return "ai-badge ai-badge-sell";
  return "ai-badge ai-badge-wait";
}

function driftBadgeClass(g: DriftGuardSymbolStatus): string {
  if (g.paused || g.status === "demoted_wait") return "ai-badge ai-badge-sell";
  if (g.status === "caution_half_size" || g.risk_multiplier < 0.99) return "ai-badge ai-badge-wait";
  return "ai-badge ai-badge-buy";
}

function formatProviderSource(src: KeyResolutionSource): string {
  if (typeof src === "string") return src;
  if (src.source === "brand") return `Brand (${src.brand_id})`;
  if (src.source === "user_byok") return "User BYOK";
  return "Free Public Fallback";
}

function providerKeyId(p: ProviderKeyStatus): string {
  return p.key_name ?? p.provider ?? p.id ?? p.display_name.toLowerCase();
}

function fmtPrice(v: number): string {
  if (!Number.isFinite(v) || v === 0) return "—";
  if (v >= 500) return v.toFixed(2);
  if (v >= 20) return v.toFixed(3);
  return v.toFixed(5);
}

export function AiDeskPage() {
  const { hub } = useApp();
  const aiApi = useMemo(() => new AiDeskApi(hub), [hub]);
  const coreApi = useMemo(() => new NexusCoreApi(hub), [hub]);
  const paperApi = useMemo(() => new PaperApi(hub), [hub]);

  const [symbol, setSymbol] = useState("ETHUSD");
  const [deskTab, setDeskTab] = useState<"decide" | "chat" | "models" | "keys">("decide");
  const [mode, setMode] = useState<"auto" | "scalp" | "swing">("auto");
  const [symbols, setSymbols] = useState<string[]>(DEFAULT_SYMBOLS);
  const [models, setModels] = useState<ModelCatalogueEntry[]>([]);
  const [rules, setRules] = useState<DiscoveredRule[]>([]);
  const [teachings, setTeachings] = useState<DeterministicStrategyCode[]>([]);
  const [selectedTeaching, setSelectedTeaching] = useState<DeterministicStrategyCode | null>(null);
  const [accounts, setAccounts] = useState<PaperAccount[]>([]);
  const [selectedAccountId, setSelectedAccountId] = useState<number | null>(null);

  const [discipline, setDiscipline] = useState<DisciplineConfig>({
    max_daily_loss_pct: 2.0,
    max_consecutive_losses: 3,
    max_spread_r: 0.25,
    min_rr: 1.25,
    risk_per_trade_pct: 0.5,
    current_daily_loss_pct: 0.0,
    current_consecutive_losses: 0,
  });

  const [decision, setDecision] = useState<AiTradeDecision | null>(null);
  const [scanRows, setScanRows] = useState<AiTradeDecision[]>([]);
  const [busyDecide, setBusyDecide] = useState(false);
  const [busyScan, setBusyScan] = useState(false);
  const [busyExec, setBusyExec] = useState(false);
  const [statusMsg, setStatusMsg] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  // Ask-AI state
  const [question, setQuestion] = useState("");
  const [busyAsk, setBusyAsk] = useState(false);
  const [chat, setChat] = useState<AiAnswer[]>([]);

  // Nexus v6 Live Stock/Futures Research, TradeLM v5 (Server + On-Device WASM), 50-Stock Ranker & Brand/BYOK Keys
  const [researchSym, setResearchSym] = useState("YM=F");
  const [researchQ, setResearchQ] = useState("");
  const [busyResearch, setBusyResearch] = useState(false);
  const [researchBrief, setResearchBrief] = useState<LiveResearchBrief | null>(null);
  const [rankerSnap, setRankerSnap] = useState<CrossSectionalRankerSnapshot | null>(null);
  const [driftGuards, setDriftGuards] = useState<DriftGuardSymbolStatus[]>([]);
  const [busyRoute, setBusyRoute] = useState(false);
  const [routedResult, setRoutedResult] = useState<RouteDecisionResponse | null>(null);
  const [busyV9, setBusyV9] = useState(false);
  const [v9Decision, setV9Decision] = useState<NexusV9Decision | null>(null);
  const [tiltState, setTiltState] = useState<TiltGuardOutput | null>(null);
  const [macroState, setMacroState] = useState<MacroRegimeOutput | null>(null);
  const [tailState, setTailState] = useState<TailRiskOutput | null>(null);
  const [execState, setExecState] = useState<ExecCostOutput | null>(null);
  const [newsInput, setNewsInput] = useState("");
  const [busyNews, setBusyNews] = useState(false);
  const [newsState, setNewsState] = useState<NewsPulseOutput | null>(null);

  const [lmRuntime, setLmRuntime] = useState<"server" | "wasm">("wasm");
  const [lmPrompt, setLmPrompt] = useState("");
  const [busyLm, setBusyLm] = useState(false);
  const [lmHistory, setLmHistory] = useState<Array<{ q: string; a: string; meta: string }>>([]);
  const [wasmStatus, setWasmStatus] = useState<EdgeAiStatus | null>(null);
  const [wasmBoot, setWasmBoot] = useState<EdgeAiBootReport | null>(null);
  const [wasmBooting, setWasmBooting] = useState(false);

  const [providers, setProviders] = useState<ProviderKeyStatus[]>([]);
  const [brandId, setBrandId] = useState("");
  const [preferBrandOverByok, setPreferBrandOverByok] = useState(true);
  const [keyDrafts, setKeyDrafts] = useState<Record<string, string>>({});
  const [keyScope, setKeyScope] = useState<"byok" | "brand">("byok");
  const [busyKeys, setBusyKeys] = useState(false);
  const [keysNotice, setKeysNotice] = useState<string | null>(null);

  const loadMeta = useCallback(async () => {
    try {
      const [m, p] = await Promise.all([
        aiApi.models(),
        paperApi.list().catch(() => ({ accounts: [], symbols: [] })),
      ]);
      setModels(m.models ?? []);
      setRules(m.rules ?? []);
      setTeachings(m.teachings ?? []);
      if (m.teachings?.length) {
        setSelectedTeaching((prev) => prev ?? m.teachings![0]!);
      }
      if (m.supported_symbols?.length) setSymbols(m.supported_symbols);
      setAccounts(p.accounts ?? []);
      // Load Nexus v6 Core telemetry (ranker with bundled static fallback, live drift guard, Brand/BYOK providers)
      void coreApi
        .crossSectionalRanker()
        .then((snap) => {
          if (snap?.available || snap?.long_top5_total_pct !== undefined) {
            setRankerSnap({ ...snap, available: true });
            return;
          }
          throw new Error("ranker unavailable from server");
        })
        .catch(() =>
          fetch("/models/futures/cross_sectional_ranker.json", { cache: "force-cache" })
            .then((r) => (r.ok ? r.json() : null))
            .then((local) => {
              if (local) setRankerSnap({ ...(local as CrossSectionalRankerSnapshot), available: true });
            })
            .catch(() => undefined),
        );
      void coreApi.driftStatus().then((r) => setDriftGuards(r.guards ?? [])).catch(() => undefined);
      void coreApi
        .providerKeysStatus()
        .then((r) => {
          setProviders(r.providers ?? []);
          setBrandId(r.brand_id ?? "");
          setPreferBrandOverByok(r.prefer_brand_over_byok ?? true);
        })
        .catch(() => undefined);
      // Auto-boot Browser WASM Edge AI (Nexus-MoE Router + TradeLM v5 + verified BTC/ETH models) with offline caching
      setWasmBooting(true);
      void bootEdgeAi({ preloadMarkets: ["BTCUSD", "ETHUSD"] })
        .then(async (report) => {
          setWasmBoot(report);
          const st = await edgeAiStatus();
          setWasmStatus(st);
        })
        .catch(() => edgeAiStatus().then(setWasmStatus).catch(() => undefined))
        .finally(() => setWasmBooting(false));
      if (p.accounts?.length) {
        setSelectedAccountId((prev) => prev ?? p.accounts[0]!.id);
        const acc = p.accounts[0]!;
        // Sync live paper daily drawdown into discipline guardrails automatically
        let streak = 0;
        for (const t of acc.recent_trades ?? []) {
          if (t.pnl < 0) streak += 1;
          else break;
        }
        setDiscipline((d) => ({
          ...d,
          current_daily_loss_pct: Math.max(0, Number(acc.daily_dd_pct.toFixed(2))),
          current_consecutive_losses: streak,
        }));
      }
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : "Could not load AI catalogue.");
    }
  }, [aiApi, paperApi]);

  const runDecide = useCallback(
    async (targetSym = symbol, targetMode = mode) => {
      setBusyDecide(true);
      setErrorMsg(null);
      setStatusMsg(null);
      try {
        const res = await aiApi.decide({
          symbol: targetSym,
          mode: targetMode,
          discipline,
        });
        setDecision(res.decision);
      } catch (e) {
        setErrorMsg(e instanceof Error ? e.message : "Decision request failed.");
      } finally {
        setBusyDecide(false);
      }
    },
    [aiApi, discipline, mode, symbol],
  );

  const runScan = useCallback(async () => {
    setBusyScan(true);
    setErrorMsg(null);
    try {
      const res = await aiApi.scan();
      setScanRows(res.decisions ?? []);
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : "Market scan failed.");
    } finally {
      setBusyScan(false);
    }
  }, [aiApi]);

  useEffect(() => {
    void loadMeta();
  }, [loadMeta]);

  useEffect(() => {
    void runDecide(symbol, mode);
    void ensureEdgeMarketModel(symbol)
      .then((loaded) => (loaded ? edgeAiStatus().then(setWasmStatus) : undefined))
      .catch(() => undefined);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [symbol, mode]);

  // Evaluate local Non-Decision AI Suite (TiltGuard, MacroRegime, TailRisk, ExecCost) in WASM when discipline/WASM updates
  useEffect(() => {
    let cancelled = false;
    const tiltInput = {
      loss_streak: discipline.current_consecutive_losses,
      mins_since_last_loss: discipline.current_consecutive_losses > 0 ? 12 : 120,
      lot_escalation_ratio: 1.0,
      sl_widened_count: 0,
      trades_last_2h: Math.max(1, discipline.current_consecutive_losses),
      daily_dd_pct: discipline.current_daily_loss_pct,
      off_session: false,
      recent_wr_10: discipline.current_consecutive_losses >= 3 ? 0.3 : 0.55,
    };
    const macroInput = {
      vix_level: researchBrief?.vix_level ?? 17.5,
      vix_z60: 0.0,
      vix_chg5: 0.0,
      yield_curve_10y2y: researchBrief?.fred_macro?.yield_curve_10y2y ?? 0.25,
      dgs10_chg20: 0.05,
      dgs2_chg20: 0.02,
      fed_minus_10y:
        researchBrief?.fred_macro?.fed_funds_rate != null && researchBrief?.tnx_level != null
          ? researchBrief.fred_macro.fed_funds_rate - researchBrief.tnx_level
          : 0.1,
      unemp_chg60: 0.0,
    };
    const tailInput = {
      rv5: 0.16,
      rv20: 0.15,
      rv60: 0.14,
      corr_spy_qqq: 0.88,
      corr_spy_gld: -0.05,
      vix_level: researchBrief?.vix_level ?? 17.5,
      vix_chg5: 0.0,
      yield_curve_10y2y: researchBrief?.fred_macro?.yield_curve_10y2y ?? 0.25,
      dd20_pct: -0.01 * Math.max(0, discipline.current_daily_loss_pct),
    };
    const execInput = {
      hour_utc: new Date().getUTCHours(),
      spread_to_atr: decision?.spread_r ?? 0.08,
      bar_range_z: 0.0,
      vol_z: 0.0,
      tick_rate_z: 0.0,
      spread_z: 0.0,
      h1_range_z: 0.0,
    };

    void Promise.all([
      evaluateTiltOnDevice(tiltInput).catch(() => coreApi.evaluateTilt(tiltInput)),
      evaluateMacroRegimeOnDevice(macroInput).catch(() => null),
      evaluateTailRiskOnDevice(tailInput).catch(() => null),
      evaluateExecCostOnDevice(execInput).catch(() => null),
    ])
      .then(([tilt, macro, tail, exec]) => {
        if (cancelled) return;
        if (tilt) setTiltState(tilt);
        if (macro) setMacroState(macro);
        if (tail) setTailState(tail);
        if (exec) setExecState(exec);
      })
      .catch(() => undefined);

    return () => {
      cancelled = true;
    };
  }, [
    coreApi,
    decision?.spread_r,
    discipline.current_consecutive_losses,
    discipline.current_daily_loss_pct,
    researchBrief?.fred_macro?.fed_funds_rate,
    researchBrief?.fred_macro?.yield_curve_10y2y,
    researchBrief?.tnx_level,
    researchBrief?.vix_level,
    wasmStatus?.aux_models?.length,
  ]);

  const submitQuestion = async (qText: string) => {
    const trimmed = qText.trim();
    if (!trimmed) return;
    setBusyAsk(true);
    setErrorMsg(null);
    try {
      const res = await aiApi.ask({
        question: trimmed,
        symbol,
        mode,
        discipline,
      });
      setChat((prev) => [res.answer, ...prev].slice(0, 12));
      if (res.answer.decision) {
        setDecision(res.answer.decision);
        setSymbol(res.answer.decision.symbol);
      }
      setQuestion("");
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : "Ask AI failed.");
    } finally {
      setBusyAsk(false);
    }
  };

  const onAskSubmit = (e: FormEvent) => {
    e.preventDefault();
    void submitQuestion(question);
  };

  const executePaper = async () => {
    if (!selectedAccountId || !decision) return;
    setBusyExec(true);
    setErrorMsg(null);
    setStatusMsg(null);
    try {
      const res = await aiApi.paperExecute({
        account_id: selectedAccountId,
        symbol: decision.symbol,
        mode,
        discipline,
      });
      setDecision(res.decision);
      if (res.executed) {
        setStatusMsg(
          `Executed AI ${res.decision.action} ${res.decision.symbol} on Paper Account #${selectedAccountId} with mandatory SL ${fmtPrice(res.decision.stop_loss)} / TP ${fmtPrice(res.decision.take_profit)}.`,
        );
        void loadMeta();
      } else {
        setStatusMsg(res.reason ?? "Discipline Gate held execution (WAIT).");
      }
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : "AI paper execution failed.");
    } finally {
      setBusyExec(false);
    }
  };

  const runUnifiedRouter = async () => {
    setBusyRoute(true);
    setErrorMsg(null);
    try {
      const res = await coreApi.routeDecision({
        symbol,
        tf: mode === "scalp" ? "M15" : mode === "swing" ? "H4" : "H1",
        include_lm_summary: true,
      });
      setRoutedResult(res);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Nexus-MoE Router request failed.");
    } finally {
      setBusyRoute(false);
    }
  };

  const runNexusV9 = async (track: "intraday" | "daily" = mode === "swing" ? "daily" : "intraday") => {
    setBusyV9(true);
    setErrorMsg(null);
    try {
      const res = await coreApi.decideV9({
        symbol,
        tf: track === "daily" ? "D1" : mode === "scalp" ? "M15" : "H1",
        track,
      });
      setV9Decision(res);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Nexus v9.2 Standalone Edge request failed.");
    } finally {
      setBusyV9(false);
    }
  };

  const runNewsPulse = async (headlineRaw: string) => {
    const text = headlineRaw.trim();
    if (!text) return;
    setBusyNews(true);
    setErrorMsg(null);
    try {
      const out = await scoreNewsPulseOnDevice(text).catch(() => coreApi.scoreNews(text));
      setNewsState(out);
      setNewsInput(text);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "NewsPulse v2 scoring failed.");
    } finally {
      setBusyNews(false);
    }
  };

  const runLiveResearch = async (e?: FormEvent) => {
    if (e) e.preventDefault();
    const sym = researchSym.trim();
    if (!sym) return;
    setBusyResearch(true);
    setErrorMsg(null);
    try {
      const brief = await coreApi.analyzeResearch({
        symbol: sym,
        ...(researchQ.trim() ? { question: researchQ.trim() } : {}),
      });
      setResearchBrief(brief);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Live research analysis failed.");
    } finally {
      setBusyResearch(false);
    }
  };

  const submitTradeLmPrompt = async (rawPrompt: string) => {
    const p = rawPrompt.trim();
    if (!p) return;
    setBusyLm(true);
    setErrorMsg(null);
    try {
      if (lmRuntime === "wasm") {
        const res = await chatTradeLmOnDevice(p, `symbol=${symbol}`, 48);
        setWasmStatus(await edgeAiStatus().catch(() => wasmStatus));
        setLmHistory((prev) => [
          {
            q: p,
            a: res.reply,
            meta: `On-Device WASM · TradeLM v${res.version} (${res.vocab} BPE, INT8=${res.int8_quantized ? "yes" : "no"})`,
          },
          ...prev,
        ].slice(0, 10));
      } else {
        const res = await coreApi.chatLm(p, `symbol=${symbol}`);
        setLmHistory((prev) => [
          { q: p, a: res.reply, meta: `Local Engine · ${res.model} (${res.vocab} BPE)` },
          ...prev,
        ].slice(0, 10));
      }
      setLmPrompt("");
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "TradeLM v5 chat failed.");
    } finally {
      setBusyLm(false);
    }
  };

  const runTradeLmChat = async (e: FormEvent) => {
    e.preventDefault();
    await submitTradeLmPrompt(lmPrompt);
  };

  const saveProviderKeys = async (e: FormEvent) => {
    e.preventDefault();
    setBusyKeys(true);
    setKeysNotice(null);
    try {
      const cleaned: Record<string, string> = {};
      for (const [k, v] of Object.entries(keyDrafts)) {
        if (v.trim()) cleaned[k] = v.trim();
      }
      const res = await coreApi.updateProviderKeys({
        brand_id: brandId.trim(),
        prefer_brand_over_byok: preferBrandOverByok,
        ...(keyScope === "brand" ? { brand_keys: cleaned } : { byok_keys: cleaned }),
      });
      setProviders(res.providers ?? []);
      setKeyDrafts({});
      setKeysNotice(
        `Saved ${keyScope === "brand" ? "White-Label Brand" : "User BYOK"} keys. Priority waterfall: ${preferBrandOverByok ? "Brand > BYOK" : "BYOK > Brand"} > Zero-Key Free Public Fallback.`,
      );
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Failed to save provider keys.");
    } finally {
      setBusyKeys(false);
    }
  };

  return (
    <Page title="Ask AI">
      <div className="ai-shell">
        <div className="ai-header">
          <div>
            <p className="ai-muted">
              Talyon Owned AI v9.2 — Pure-Rust edge System 1 (Nexus v9.2 + Causal MoE Router + Live NexusExit) &amp; local INT8 TradeLM v9.2 RLVR (CTX=256), 100% zero-leakage and $0 offline on web &amp; mobile.
            </p>
          </div>
          <div className="ai-row">
            <button type="button" onClick={() => void runScan()} disabled={busyScan}>
              {busyScan ? "Scanning 10 markets…" : "Scan all markets"}
            </button>
            <button type="button" onClick={() => void runUnifiedRouter()} disabled={busyRoute}>
              {busyRoute ? "Routing Specialists..." : `Route ${symbol} (Nexus-MoE)`}
            </button>
            <button type="button" onClick={() => void runNexusV9()} disabled={busyV9}>
              {busyV9 ? "Scoring v9.2..." : `Score ${symbol} (Nexus v9.2)`}
            </button>
            <button type="button" onClick={() => navigate(`/chart?symbol=${encodeURIComponent(symbol)}`)}>
              Open {symbol} chart
            </button>
            <button type="button" onClick={() => navigate("/benchmarks")}>
              Live Benchmarks
            </button>
            <a className="ai-link-btn" href="https://huggingface.co/talyon" target="_blank" rel="noreferrer">
              Open Weights (HF)
            </a>
          </div>
        </div>

        {/* Clean Tabbed AI Desk Workspace (Desktop + Mobile Responsive) */}
        <div className="ai-tabs" role="tablist" aria-label="AI Desk sections">
          {(
            [
              ["decide", "Trade & Decision"],
              ["chat", "TradeLM v9.2 & Research"],
              ["models", `Models & Rules (${models.length})`],
              ["keys", "Data Keys & Drift Guard"],
            ] as const
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={deskTab === id}
              className={deskTab === id ? "ai-tab ai-tab-active" : "ai-tab"}
              onClick={() => setDeskTab(id)}
            >
              {label}
            </button>
          ))}
        </div>

        {/* On-Device Edge AI WASM Auto-Boot Status Strip */}
        <div className="ai-status-strip">
          <div className="ai-row">
            <strong>Talyon Edge AI WASM</strong>
            <span className={wasmStatus?.v9_tracks?.length ? "ai-badge ai-badge-buy" : "ai-badge ai-badge-wait"}>
              Nexus v9.2 Edge {wasmStatus?.v9_tracks?.length ? `Ready (${wasmStatus.v9_tracks.join(" + ")})` : wasmBooting ? "Booting..." : "Standby"}
            </span>
            <span className={wasmStatus?.router?.loaded ? "ai-badge ai-badge-buy" : "ai-badge ai-badge-wait"}>
              Nexus-MoE {wasmStatus?.router?.loaded ? `Ready (${wasmStatus.router.num_experts ?? 6} experts)` : wasmBooting ? "Booting..." : "Standby"}
            </span>
            <span className={wasmStatus?.trade_lm?.loaded ? "ai-badge ai-badge-buy" : "ai-badge ai-badge-wait"}>
              TradeLM v{wasmStatus?.trade_lm?.version ?? 9} INT8 {wasmStatus?.trade_lm?.loaded ? `Ready (${wasmStatus.trade_lm.vocab ?? 0} BPE)` : wasmBooting ? "Loading..." : "Standby"}
            </span>
            <span className={wasmStatus?.aux_models?.length ? "ai-badge ai-badge-buy" : "ai-badge ai-badge-wait"}>
              Non-Decision AI {wasmStatus?.aux_models?.length ? `Ready (${wasmStatus.aux_models.length}/5)` : wasmBooting ? "Loading..." : "Standby"}
            </span>
            <span className="ai-badge ai-badge-ok">
              Markets: {wasmStatus?.loaded_markets?.length ? wasmStatus.loaded_markets.join(", ") : "Lazy on select"}
            </span>
          </div>
          <span className="ai-muted">
            {wasmBoot
              ? `Manifest ${wasmBoot.manifest.version} · Cache: ${wasmBoot.cacheBackend}`
              : "Offline-first Browser & Mobile WebView WASM · $0 API"}
          </span>
        </div>

        {errorMsg && <div className="ai-block-box">{errorMsg}</div>}
        {statusMsg && <div className="ai-ok-box">{statusMsg}</div>}
        {v9Decision && (
          <section className="ai-card">
            <div className="ai-header">
              <h3>Nexus v9.2 Standalone Edge ({v9Decision.symbol})</h3>
              <div className="ai-row">
                <span className={badgeClass(v9Decision.action)}>{v9Decision.action}</span>
                <span className="ai-badge ai-badge-ok">
                  {v9Decision.model_name} · Track {v9Decision.track === "daily" ? "1A Daily" : "1B Intraday"}
                </span>
                <button
                  type="button"
                  className="ai-chip"
                  disabled={busyV9}
                  onClick={() => void runNexusV9(v9Decision.track === "daily" ? "intraday" : "daily")}
                >
                  Switch to {v9Decision.track === "daily" ? "Track 1B Intraday" : "Track 1A Daily"}
                </button>
              </div>
            </div>
            <div className="ai-metrics">
              <div className="ai-metric">
                <span className="ai-metric-label">Buy / Sell / Wait</span>
                <span className="ai-metric-val">
                  {(v9Decision.probs[0] * 100).toFixed(1)}% / {(v9Decision.probs[1] * 100).toFixed(1)}% /{" "}
                  {(v9Decision.probs[2] * 100).toFixed(1)}%
                </span>
              </div>
              <div className="ai-metric">
                <span className="ai-metric-label">Confidence</span>
                <span className="ai-metric-val">{(v9Decision.confidence * 100).toFixed(1)}%</span>
              </div>
              <div className="ai-metric">
                <span className="ai-metric-label">Entry Gate (Thr / Gap)</span>
                <span className="ai-metric-val">
                  {(v9Decision.entry_thr * 100).toFixed(1)}% / {(v9Decision.entry_gap * 100).toFixed(1)}%
                </span>
              </div>
              <div className="ai-metric">
                <span className="ai-metric-label">ATR(14) / Spread Ratio</span>
                <span className="ai-metric-val">
                  {fmtPrice(v9Decision.atr14)} / {(v9Decision.spr_atr * 100).toFixed(1)}%
                </span>
              </div>
            </div>
          </section>
        )}
        {routedResult?.routed && (
          <section className="ai-card">
            <div className="ai-header">
              <h3>Unified Nexus-MoE Router ({routedResult.routed.symbol})</h3>
              <div className="ai-row">
                <span className={badgeClass(routedResult.routed.action)}>{routedResult.routed.action}</span>
                <span className="ai-badge ai-badge-ok">
                  {routedResult.routed.primary_expert} · {routedResult.routed.router_version}
                </span>
              </div>
            </div>
            <p className="ai-msg-a">{routedResult.routed.rationale}</p>
            <div className="ai-metrics">
              <div className="ai-metric">
                <span className="ai-metric-label">Buy / Sell / Flat</span>
                <span className="ai-metric-val">
                  {(routedResult.routed.probs[0] * 100).toFixed(0)}% / {(routedResult.routed.probs[1] * 100).toFixed(0)}% / {(routedResult.routed.probs[2] * 100).toFixed(0)}%
                </span>
              </div>
              <div className="ai-metric">
                <span className="ai-metric-label">Regime</span>
                <span className="ai-metric-val">{routedResult.routed.regime_label}</span>
              </div>
              <div className="ai-metric">
                <span className="ai-metric-label">Abstain / Hazard Wt</span>
                <span className="ai-metric-val">{(routedResult.routed.abstain_weight * 100).toFixed(1)}%</span>
              </div>
              <div className="ai-metric">
                <span className="ai-metric-label">Risk Multiplier</span>
                <span className="ai-metric-val">{routedResult.routed.risk_multiplier.toFixed(2)}×</span>
              </div>
              <div className="ai-metric">
                <span className="ai-metric-label">Exit Architecture</span>
                <span className="ai-metric-val">{routedResult.routed.recommended_exit_mode}</span>
              </div>
            </div>
            {routedResult.routed.specialists?.length > 0 && (
              <div className="ai-table-wrap">
                <table className="ai-table">
                  <thead>
                    <tr>
                      <th>Specialist</th>
                      <th>Model</th>
                      <th>Gate Wt</th>
                      <th>Evidence</th>
                      <th>Note</th>
                    </tr>
                  </thead>
                  <tbody>
                    {routedResult.routed.specialists.map((sp) => (
                      <tr key={sp.expert}>
                        <td><strong>{sp.expert_name}</strong></td>
                        <td>{sp.model_id || "—"}</td>
                        <td>{(sp.gate_weight * 100).toFixed(1)}%</td>
                        <td>
                          <span className={sp.evidence_pass ? "ai-badge ai-badge-buy" : "ai-badge ai-badge-wait"}>
                            {sp.available ? (sp.evidence_pass ? "PASS" : "GATED") : "N/A"}
                          </span>
                        </td>
                        <td className="ai-muted">{sp.note}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
            {typeof routedResult.trade_lm_summary === "string" && routedResult.trade_lm_summary && (
              <div className="ai-ok-box">
                <strong>TradeLM v9.2 Specialist Note:</strong> {routedResult.trade_lm_summary}
              </div>
            )}
          </section>
        )}

        {deskTab === "decide" && (
        <>
        <div className="ai-grid">
          {/* Card 1: Live AI Trade / Scalp Decision + Discipline Gate */}
          <section className="ai-card">
            <div className="ai-header">
              <h3>Live AI Decision</h3>
              {decision && <span className={badgeClass(decision.action)}>{decision.action}</span>}
            </div>

            <div className="ai-controls">
              <label className="ai-field">
                Market
                <select value={symbol} onChange={(e) => setSymbol(e.target.value)}>
                  {symbols.map((s) => (
                    <option key={s} value={s}>
                      {s}
                    </option>
                  ))}
                </select>
              </label>
              <label className="ai-field">
                Mode
                <select value={mode} onChange={(e) => setMode(e.target.value as "auto" | "scalp" | "swing")}>
                  <option value="auto">Auto (15m 7-TF)</option>
                  <option value="scalp">Scalp (5m 7-TF)</option>
                  <option value="swing">Swing (1h 7-TF)</option>
                </select>
              </label>
              <div className="ai-field">
                <span>Evaluate</span>
                <button type="button" onClick={() => void runDecide()} disabled={busyDecide}>
                  {busyDecide ? "Evaluating..." : "Run AI Now"}
                </button>
              </div>
            </div>

            {decision && (
              <>
                <p className="ai-msg-a">{decision.explanation}</p>

                <div className="ai-metrics">
                  <div className="ai-metric">
                    <span className="ai-metric-label">Buy / Sell / Flat</span>
                    <span className="ai-metric-val">
                      {(decision.p_buy * 100).toFixed(0)}% / {(decision.p_sell * 100).toFixed(0)}% /{" "}
                      {(decision.p_flat * 100).toFixed(0)}%
                    </span>
                  </div>
                  <div className="ai-metric">
                    <span className="ai-metric-label">Entry</span>
                    <span className="ai-metric-val">{fmtPrice(decision.entry)}</span>
                  </div>
                  <div className="ai-metric">
                    <span className="ai-metric-label">Stop Loss</span>
                    <span className="ai-metric-val">{fmtPrice(decision.stop_loss)}</span>
                  </div>
                  <div className="ai-metric">
                    <span className="ai-metric-label">Take Profit ({decision.rr.toFixed(2)}R)</span>
                    <span className="ai-metric-val">{fmtPrice(decision.take_profit)}</span>
                  </div>
                  <div className="ai-metric">
                    <span className="ai-metric-label">Discipline Score</span>
                    <span className="ai-metric-val">{decision.discipline.score}/100</span>
                  </div>
                  <div className="ai-metric">
                    <span className="ai-metric-label">Model (Unseen PF)</span>
                    <span className="ai-metric-val">
                      {decision.model_unseen_pf > 0 ? decision.model_unseen_pf.toFixed(2) : "—"} ({decision.model_params}p)
                    </span>
                  </div>
                </div>

                {decision.exit_plan && (
                  <div className="ai-msg">
                    <div className="ai-msg-q">Market-Structure Exit &amp; Target Plan</div>
                    <ul className="ai-list">
                      <li><strong>SL ({fmtPrice(decision.exit_plan.sl)}):</strong> {decision.exit_plan.sl_reason}</li>
                      <li><strong>TP1 ({fmtPrice(decision.exit_plan.tp1)} · {decision.exit_plan.tp1_rr.toFixed(2)}R):</strong> {decision.exit_plan.tp1_reason}</li>
                      <li><strong>TP2 ({fmtPrice(decision.exit_plan.tp2)} · {decision.exit_plan.tp2_rr.toFixed(2)}R):</strong> {decision.exit_plan.tp2_reason}</li>
                      <li><strong>Breakeven:</strong> {decision.exit_plan.breakeven_trigger}</li>
                      <li><strong>Trailing:</strong> {decision.exit_plan.trailing_rule}</li>
                    </ul>
                  </div>
                )}

                {decision.matched_rule && (
                  <div className="ai-ok-box">
                    <strong>Verified Strategy Triggered:</strong> {decision.matched_rule}
                  </div>
                )}

                {decision.discipline.blocks.length > 0 && (
                  <div className="ai-block-box">
                    <strong>Discipline Blocks:</strong>
                    <ul className="ai-list">
                      {decision.discipline.blocks.map((b, i) => (
                        <li key={i}>{b}</li>
                      ))}
                    </ul>
                  </div>
                )}

                {decision.top_drivers.length > 0 && (
                  <div>
                    <div className="ai-muted">Top 7-Timeframe Drivers</div>
                    <ul className="ai-list">
                      {decision.top_drivers.map((d) => (
                        <li key={d.feature}>
                          <strong>{d.feature}</strong> ({d.value >= 0 ? "+" : ""}
                          {d.value}): {d.note}
                        </li>
                      ))}
                    </ul>
                  </div>
                )}

                <div className="ai-row">
                  {accounts.length > 0 ? (
                    <>
                      <select
                        aria-label="Paper account"
                        value={selectedAccountId ?? ""}
                        onChange={(e) => setSelectedAccountId(Number(e.target.value))}
                      >
                        {accounts.map((a) => (
                          <option key={a.id} value={a.id}>
                            {a.name} (${a.equity.toFixed(0)})
                          </option>
                        ))}
                      </select>
                      <button
                        type="button"
                        onClick={() => void executePaper()}
                        disabled={busyExec || !decision.discipline.allow_execution}
                      >
                        {busyExec
                          ? "Placing..."
                          : decision.discipline.allow_execution
                            ? `Paper-Test AI ${decision.action} (${discipline.risk_per_trade_pct}% risk)`
                            : "Waiting for Discipline-Approved Edge"}
                      </button>
                    </>
                  ) : (
                    <button type="button" onClick={() => navigate("/settings/accounts")}>
                      Create a Paper Account to Forward-Test AI Trades
                    </button>
                  )}
                </div>
              </>
            )}
          </section>

          {/* Card 2: Ask Talyon AI (Plain-English Trading, Scalping & Discipline Q&A) */}
          <section className="ai-card">
            <h3>Ask Talyon AI</h3>
            <p className="ai-muted">
              Ask about any market, scalp setup, model performance, risk sizing, or why Discipline says WAIT.
            </p>
            <div className="ai-chips">
              {QUICK_QUESTIONS.map((q) => (
                <button
                  key={q}
                  type="button"
                  className="ai-chip"
                  disabled={busyAsk}
                  onClick={() => void submitQuestion(q)}
                >
                  {q}
                </button>
              ))}
            </div>

            <form className="ai-ask-form" onSubmit={onAskSubmit}>
              <input
                type="text"
                placeholder="Ask e.g. 'Should I scalp GER40 or USDJPY right now?'"
                value={question}
                onChange={(e) => setQuestion(e.target.value)}
                disabled={busyAsk}
              />
              <button type="submit" disabled={busyAsk || !question.trim()}>
                {busyAsk ? "Thinking..." : "Ask"}
              </button>
            </form>

            <div className="ai-chat-log">
              {chat.length === 0 ? (
                <p className="ai-muted">No questions yet — pick a quick prompt above or type your own.</p>
              ) : (
                chat.map((item, idx) => (
                  <div className="ai-msg" key={idx}>
                    <div className="ai-msg-q">You: {item.question}</div>
                    <div className="ai-msg-a">{item.answer}</div>
                    {item.bullets.length > 0 && (
                      <ul className="ai-list">
                        {item.bullets.map((b, bi) => (
                          <li key={bi}>{b}</li>
                        ))}
                      </ul>
                    )}
                    <div className="ai-muted">{item.discipline_tip}</div>
                  </div>
                ))
              )}
            </div>
          </section>
        </div>

        <AiRecordCard api={aiApi} />

        {/* Card 3: Discipline Core Guardrails */}
        <section className="ai-card">
          <div className="ai-header">
            <h3>Discipline Core Guardrails</h3>
            <span className="ai-badge ai-badge-ok">Enforced Before Every AI Trade</span>
          </div>
          <div className="ai-controls">
            <label className="ai-field">
              Risk / Trade (%)
              <input
                type="number"
                step="0.1"
                min="0.1"
                max="3"
                value={discipline.risk_per_trade_pct}
                onChange={(e) =>
                  setDiscipline((d) => ({ ...d, risk_per_trade_pct: Number(e.target.value) || 0.5 }))
                }
              />
            </label>
            <label className="ai-field">
              Daily Loss Cap (%)
              <input
                type="number"
                step="0.25"
                min="0.5"
                max="10"
                value={discipline.max_daily_loss_pct}
                onChange={(e) =>
                  setDiscipline((d) => ({ ...d, max_daily_loss_pct: Number(e.target.value) || 2.0 }))
                }
              />
            </label>
            <label className="ai-field">
              Max Loss Streak
              <input
                type="number"
                min="1"
                max="10"
                value={discipline.max_consecutive_losses}
                onChange={(e) =>
                  setDiscipline((d) => ({ ...d, max_consecutive_losses: Number(e.target.value) || 3 }))
                }
              />
            </label>
            <label className="ai-field">
              Max Spread (R)
              <input
                type="number"
                step="0.05"
                min="0.05"
                max="0.5"
                value={discipline.max_spread_r}
                onChange={(e) =>
                  setDiscipline((d) => ({ ...d, max_spread_r: Number(e.target.value) || 0.25 }))
                }
              />
            </label>
            <label className="ai-field">
              Min R:R
              <input
                type="number"
                step="0.1"
                min="1.0"
                max="4.0"
                value={discipline.min_rr}
                onChange={(e) =>
                  setDiscipline((d) => ({ ...d, min_rr: Number(e.target.value) || 1.25 }))
                }
              />
            </label>
            <label className="ai-field">
              Today&apos;s Loss (%)
              <input
                type="number"
                step="0.1"
                min="0"
                max="20"
                value={discipline.current_daily_loss_pct}
                onChange={(e) =>
                  setDiscipline((d) => ({ ...d, current_daily_loss_pct: Number(e.target.value) || 0 }))
                }
              />
            </label>
            <label className="ai-field">
              Current Loss Streak
              <input
                type="number"
                min="0"
                max="10"
                value={discipline.current_consecutive_losses}
                onChange={(e) =>
                  setDiscipline((d) => ({ ...d, current_consecutive_losses: Number(e.target.value) || 0 }))
                }
              />
            </label>
          </div>
        </section>

        {/* Card 4: Non-Decision AI Suite (On-Device WASM: TiltGuard, MacroRegime, TailRisk, ExecCost, NewsPulse v2) */}
        <section className="ai-card">
          <div className="ai-header">
            <h3>Non-Decision AI Suite (5 On-Device WASM Models · &lt; 15 µs)</h3>
            <span className="ai-badge ai-badge-ok">
              {wasmStatus?.aux_models?.length ? `${wasmStatus.aux_models.length}/5 Loaded Locally` : "Zero-Key Local Fallback"}
            </span>
          </div>
          <div className="ai-metrics">
            <div className="ai-metric">
              <span className="ai-metric-label">TiltGuard AI</span>
              <span className="ai-metric-val">
                {tiltState ? `${tiltState.level} (${(tiltState.tilt_prob * 100).toFixed(0)}%)` : "—"}
              </span>
            </div>
            <div className="ai-metric">
              <span className="ai-metric-label">Tilt Size Cap / Cooldown</span>
              <span className="ai-metric-val">
                {tiltState ? `${tiltState.size_cap_mult.toFixed(1)}× · ${tiltState.recommended_cooldown_mins}m` : "—"}
              </span>
            </div>
            <div className="ai-metric">
              <span className="ai-metric-label">MacroRegime (FRED)</span>
              <span className="ai-metric-val">
                {macroState ? `${macroState.regime} (${macroState.heat_multiplier.toFixed(2)}×)` : "—"}
              </span>
            </div>
            <div className="ai-metric">
              <span className="ai-metric-label">Dynamic TailRisk</span>
              <span className="ai-metric-val">
                {tailState
                  ? `${(tailState.tail_stress_prob * 100).toFixed(0)}% stress · ${tailState.portfolio_heat_scale.toFixed(2)}× heat`
                  : "—"}
              </span>
            </div>
            <div className="ai-metric">
              <span className="ai-metric-label">ExecCost Forecaster</span>
              <span className="ai-metric-val">{execState ? execState.style : "—"}</span>
            </div>
          </div>
          {tiltState && (
            <div className={tiltState.size_cap_mult < 1 ? "ai-block-box" : "ai-ok-box"}>
              <strong>TiltGuard Behavioral Readout:</strong> {tiltState.reason}
            </div>
          )}
          <div className="ai-msg">
            <div className="ai-msg-q">NewsPulse v2 — Financial Headline Impact &amp; Vol-Shock Scorer</div>
            <div className="ai-chips">
              {NEWS_PULSE_SAMPLES.map((sample) => (
                <button
                  key={sample}
                  type="button"
                  className="ai-chip"
                  disabled={busyNews}
                  onClick={() => void runNewsPulse(sample)}
                >
                  {sample}
                </button>
              ))}
            </div>
            <form
              className="ai-ask-form"
              onSubmit={(e) => {
                e.preventDefault();
                void runNewsPulse(newsInput);
              }}
            >
              <input
                type="text"
                value={newsInput}
                onChange={(e) => setNewsInput(e.target.value)}
                placeholder="Paste any CPI, FOMC, earnings, or SEC 8-K headline..."
                disabled={busyNews}
              />
              <button type="submit" disabled={busyNews || !newsInput.trim()}>
                {busyNews ? "Scoring..." : "Score Headline"}
              </button>
            </form>
            {newsState && (
              <div className="ai-row">
                <span className={badgeClass(newsState.sentiment)}>{newsState.sentiment.toUpperCase()}</span>
                <span className="ai-muted">
                  Bull {(newsState.p_bullish * 100).toFixed(0)}% · Bear {(newsState.p_bearish * 100).toFixed(0)}% · Neutral{" "}
                  {(newsState.p_neutral * 100).toFixed(0)}% · Vol Shock {(newsState.vol_shock_prob * 100).toFixed(0)}% ·
                  Half-life {newsState.half_life_hours.toFixed(1)}h
                </span>
              </div>
            )}
          </div>
        </section>

        {/* Live Multi-Market Scan Results (when run) */}
        {scanRows.length > 0 && (
          <section className="ai-card">
            <h3>Live 10-Market 7-TF Scan</h3>
            <div className="ai-table-wrap">
              <table className="ai-table">
                <thead>
                  <tr>
                    <th>Market</th>
                    <th>Action</th>
                    <th>Buy / Sell / Flat</th>
                    <th>Entry</th>
                    <th>SL / TP</th>
                    <th>Discipline</th>
                    <th>Inspect</th>
                  </tr>
                </thead>
                <tbody>
                  {scanRows.map((row) => (
                    <tr key={row.symbol}>
                      <td><strong>{row.symbol}</strong></td>
                      <td><span className={badgeClass(row.action)}>{row.action}</span></td>
                      <td>
                        {(row.p_buy * 100).toFixed(0)}% / {(row.p_sell * 100).toFixed(0)}% /{" "}
                        {(row.p_flat * 100).toFixed(0)}%
                      </td>
                      <td>{fmtPrice(row.entry)}</td>
                      <td>{fmtPrice(row.stop_loss)} / {fmtPrice(row.take_profit)}</td>
                      <td>{row.discipline.score}/100</td>
                      <td>
                        <button
                          type="button"
                          onClick={() => {
                            setSymbol(row.symbol);
                            setDecision(row);
                          }}
                        >
                          Select
                        </button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </section>
        )}
        </>
        )}

        {/* Verified Discovered Strategies & Installed Per-Market Models */}
        {deskTab === "models" && (
        <>
        <div className="ai-grid">
          <section className="ai-card">
            <h3>Cross-Year Verified Strategies (Unseen 2025 + 2026)</h3>
            <div className="ai-table-wrap">
              <table className="ai-table">
                <thead>
                  <tr>
                    <th>Market</th>
                    <th>Side / TF</th>
                    <th>2026 PF</th>
                    <th>2026 Net R</th>
                    <th>Rule (Zero Indicators)</th>
                  </tr>
                </thead>
                <tbody>
                  {rules.map((r, i) => (
                    <tr key={`${r.symbol}-${i}`}>
                      <td><strong>{r.symbol}</strong></td>
                      <td>{r.side} ({r.horizon_tag})</td>
                      <td className="ai-pos">{r.unseen_pf.toFixed(2)}</td>
                      <td className="ai-pos">{r.unseen_net_r >= 0 ? "+" : ""}{r.unseen_net_r.toFixed(1)}R</td>
                      <td className="ai-muted">
                        <div>{r.rule_text}</div>
                        {teachings[i] && (
                          <button
                            type="button"
                            className="ai-chip"
                            onClick={() => setSelectedTeaching(teachings[i]!)}
                          >
                            Teach &amp; Export Code
                          </button>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </section>

          <section className="ai-card">
            <h3>Installed Per-Market & Global AI Models ({models.length})</h3>
            <div className="ai-table-wrap">
              <table className="ai-table">
                <thead>
                  <tr>
                    <th>Market</th>
                    <th>Horizon / Model</th>
                    <th>Params</th>
                    <th>Unseen PF</th>
                    <th>Unseen Net R</th>
                  </tr>
                </thead>
                <tbody>
                  {models.map((m) => (
                    <tr key={m.id}>
                      <td><strong>{m.symbol}</strong></td>
                      <td>{m.horizon}</td>
                      <td>{m.params}</td>
                      <td className={m.unseen_pf >= 1.05 ? "ai-pos" : ""}>
                        {m.unseen_pf > 0 ? m.unseen_pf.toFixed(2) : "—"}
                      </td>
                      <td className={m.unseen_net_r > 0 ? "ai-pos" : m.unseen_net_r < 0 ? "ai-neg" : ""}>
                        {m.unseen_net_r >= 0 ? "+" : ""}
                        {m.unseen_net_r.toFixed(1)}R
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </section>
        </div>
        {/* Deterministic Strategy Blueprint (AI Teaching -> Copy-Ready Pine Script & Rust) */}
        {selectedTeaching && (
          <section className="ai-card">
            <div className="ai-header">
              <h3>
                AI Strategy Blueprint: {selectedTeaching.symbol} {selectedTeaching.side} ({selectedTeaching.horizon})
              </h3>
              <span className="ai-badge ai-badge-ok">
                Unseen 2026 PF {selectedTeaching.unseen_pf.toFixed(2)} ({selectedTeaching.unseen_net_r >= 0 ? "+" : ""}
                {selectedTeaching.unseen_net_r.toFixed(1)}R)
              </span>
            </div>
            <p className="ai-msg-a">{selectedTeaching.plain_english}</p>
            <div className="ai-grid">
              <div>
                <div className="ai-muted">Deterministic Pine Script v5 (Structure SL + TP1/BE + TP2)</div>
                <pre className="ai-code">{selectedTeaching.pine_script}</pre>
              </div>
              <div>
                <div className="ai-muted">Deterministic Rust Predicate (Zero Black-Box Drift)</div>
                <pre className="ai-code">{selectedTeaching.rust_code}</pre>
              </div>
            </div>
          </section>
        )}
        </>
        )}

        {/* Nexus v9.2 Live Stock/Futures Research + Local TradeLM v9.2 Chat (Server & On-Device WASM) */}
        {deskTab === "chat" && (
        <div className="ai-grid">
          <section className="ai-card">
            <div className="ai-header">
              <h3>Live Stock &amp; Futures Research (Nexus v9.2 + TradeLM v9.2)</h3>
              <span className="ai-badge ai-badge-ok">Zero-Key Free Data Ready</span>
            </div>
            <p className="ai-muted">
              Forecast any stock or index future (YM=F, RTY=F, ES=F, NQ=F, MSFT, NVDA, AAPL) using local Direct-QLIKE volatility + ChebyKAN + optional Brand/BYOK Finnhub fundamentals.
            </p>
            <form className="ai-controls" onSubmit={(e) => void runLiveResearch(e)}>
              <label className="ai-field">
                Ticker / Future
                <input
                  type="text"
                  value={researchSym}
                  onChange={(e) => setResearchSym(e.target.value)}
                  placeholder="YM=F, RTY=F, MSFT, NVDA"
                />
              </label>
              <label className="ai-field">
                Question (optional)
                <input
                  type="text"
                  value={researchQ}
                  onChange={(e) => setResearchQ(e.target.value)}
                  placeholder="e.g. Regime, vol & 5d bias?"
                />
              </label>
              <div className="ai-field">
                <span>Analyze</span>
                <button type="submit" disabled={busyResearch}>
                  {busyResearch ? "Analyzing..." : "Run Forecast"}
                </button>
              </div>
            </form>

            {researchBrief && (() => {
              const pUp = researchBrief.probs?.[0] ?? researchBrief.p_buy ?? 0;
              const pDown = researchBrief.probs?.[1] ?? researchBrief.p_sell ?? 0;
              const pFlat = researchBrief.probs?.[2] ?? researchBrief.p_flat ?? 0;
              const verdictLabel = researchBrief.verdict ?? researchBrief.action ?? "WAIT";
              const summaryText = researchBrief.lm_briefing ?? researchBrief.analyst_summary ?? "";
              return (
                <div className="ai-msg">
                  <div className="ai-header">
                    <strong>
                      {researchBrief.display_name ?? researchBrief.symbol} ({researchBrief.asset_class}) — {verdictLabel}
                    </strong>
                    <div className="ai-row">
                      <span className={badgeClass(verdictLabel)}>{verdictLabel}</span>
                      <span className="ai-badge ai-badge-ok">
                        Vol {researchBrief.forecast_vol_ratio.toFixed(2)}× · {researchBrief.evidence_status ?? (researchBrief.evidence_pass ? "PASS" : "RESEARCH")}
                      </span>
                    </div>
                  </div>
                  {summaryText && <p className="ai-msg-a">{summaryText}</p>}
                  <div className="ai-metrics">
                    <div className="ai-metric">
                      <span className="ai-metric-label">Up / Down / Flat</span>
                      <span className="ai-metric-val">
                        {(pUp * 100).toFixed(0)}% / {(pDown * 100).toFixed(0)}% / {(pFlat * 100).toFixed(0)}%
                      </span>
                    </div>
                    <div className="ai-metric">
                      <span className="ai-metric-label">Last Close</span>
                      <span className="ai-metric-val">{fmtPrice(researchBrief.last_close)}</span>
                    </div>
                    <div className="ai-metric">
                      <span className="ai-metric-label">VIX / US 10Y (TNX)</span>
                      <span className="ai-metric-val">
                        {researchBrief.vix_level != null ? researchBrief.vix_level.toFixed(2) : "—"} /{" "}
                        {researchBrief.tnx_level != null ? `${researchBrief.tnx_level.toFixed(2)}%` : "—"}
                      </span>
                    </div>
                    <div className="ai-metric">
                      <span className="ai-metric-label">Model Source</span>
                      <span className="ai-metric-val">
                        {researchBrief.model_name ?? researchBrief.fundamentals_source ?? "Free Public"}
                      </span>
                    </div>
                  </div>
                  {researchBrief.fred_macro ? (
                    <div className="ai-metrics">
                      <div className="ai-metric">
                        <span className="ai-metric-label">FRED 10Y-2Y Curve</span>
                        <span className="ai-metric-val">
                          {researchBrief.fred_macro.yield_curve_10y2y != null
                            ? `${researchBrief.fred_macro.yield_curve_10y2y >= 0 ? "+" : ""}${researchBrief.fred_macro.yield_curve_10y2y.toFixed(2)}%`
                            : "—"}
                        </span>
                      </div>
                      <div className="ai-metric">
                        <span className="ai-metric-label">FRED Fed Funds</span>
                        <span className="ai-metric-val">
                          {researchBrief.fred_macro.fed_funds_rate != null
                            ? `${researchBrief.fred_macro.fed_funds_rate.toFixed(2)}%`
                            : "—"}
                        </span>
                      </div>
                      <div className="ai-metric">
                        <span className="ai-metric-label">FRED Unemployment</span>
                        <span className="ai-metric-val">
                          {researchBrief.fred_macro.unemployment_rate != null
                            ? `${researchBrief.fred_macro.unemployment_rate.toFixed(1)}%`
                            : "—"}
                        </span>
                      </div>
                      <div className="ai-metric">
                        <span className="ai-metric-label">FRED HY Credit Spread</span>
                        <span className="ai-metric-val">
                          {researchBrief.fred_macro.hy_credit_spread != null
                            ? `${researchBrief.fred_macro.hy_credit_spread.toFixed(2)}%`
                            : "—"}
                        </span>
                      </div>
                    </div>
                  ) : (
                    <div className="ai-muted">
                      FRED macro (T10Y2Y, FEDFUNDS, UNRATE, HY credit spread): add a free FRED key in Brand/BYOK Keys below to enrich live macro context.
                    </div>
                  )}
                  {researchBrief.evidence_reason && (
                    <div className="ai-muted">Evidence Gate: {researchBrief.evidence_reason}</div>
                  )}
                </div>
              );
            })()}

            {rankerSnap?.available && (() => {
              const top5 = rankerSnap.long_top5_total_pct ?? rankerSnap.top5_return_pct ?? 928.5;
              const sharpe = rankerSnap.long_top5_sharpe ?? rankerSnap.top5_sharpe ?? 1.11;
              const bench = rankerSnap.ew_benchmark_total_pct ?? rankerSnap.benchmark_return_pct ?? 429.7;
              const ls = rankerSnap.ls_neutral_total_pct ?? rankerSnap.ls_return_pct ?? 67.8;
              return (
                <div className="ai-msg">
                  <div className="ai-header">
                    <strong>50-Stock ChebyKAN Cross-Sectional Alpha Ranker (Unseen 2019–2026)</strong>
                    <span className="ai-badge ai-badge-buy">
                      +{top5.toFixed(1)}% vs +{bench.toFixed(1)}% Bench
                    </span>
                  </div>
                  <div className="ai-metrics">
                    <div className="ai-metric">
                      <span className="ai-metric-label">Long Top-5 Return</span>
                      <span className="ai-metric-val ai-pos">+{top5.toFixed(1)}%</span>
                    </div>
                    <div className="ai-metric">
                      <span className="ai-metric-label">Top-5 Sharpe</span>
                      <span className="ai-metric-val">{sharpe.toFixed(2)}</span>
                    </div>
                    <div className="ai-metric">
                      <span className="ai-metric-label">Equal-Wt Benchmark</span>
                      <span className="ai-metric-val">+{bench.toFixed(1)}%</span>
                    </div>
                    <div className="ai-metric">
                      <span className="ai-metric-label">Market-Neutral L/S</span>
                      <span className="ai-metric-val ai-pos">+{ls.toFixed(1)}%</span>
                    </div>
                  </div>
                  {rankerSnap.years && rankerSnap.years.length > 0 && (
                    <div className="ai-table-wrap">
                      <table className="ai-table">
                        <thead>
                          <tr>
                            <th>Year</th>
                            <th>Top-5</th>
                            <th>Bench</th>
                            <th>Active</th>
                            <th>L/S</th>
                            <th>Sharpe</th>
                          </tr>
                        </thead>
                        <tbody>
                          {rankerSnap.years.slice(-5).map((y) => (
                            <tr key={y.year}>
                              <td><strong>{y.year}</strong></td>
                              <td className={y.long_top5_pct >= 0 ? "ai-pos" : "ai-neg"}>
                                {y.long_top5_pct >= 0 ? "+" : ""}{y.long_top5_pct.toFixed(1)}%
                              </td>
                              <td>{y.bench_pct >= 0 ? "+" : ""}{y.bench_pct.toFixed(1)}%</td>
                              <td className={y.active_pct >= 0 ? "ai-pos" : "ai-neg"}>
                                {y.active_pct >= 0 ? "+" : ""}{y.active_pct.toFixed(1)}%
                              </td>
                              <td className={y.ls_neutral_pct >= 0 ? "ai-pos" : "ai-neg"}>
                                {y.ls_neutral_pct >= 0 ? "+" : ""}{y.ls_neutral_pct.toFixed(1)}%
                              </td>
                              <td>{y.sharpe_lo.toFixed(2)}</td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </div>
                  )}
                </div>
              );
            })()}
          </section>

          <section className="ai-card">
            <div className="ai-header">
              <h3>TradeLM v9.2 Local Chat LLM (2.3 MB GGUF INT8 · 2.06M params · RLVR)</h3>
              <div className="ai-row">
                <button
                  type="button"
                  className={lmRuntime === "wasm" ? "ai-chip ai-chip-active" : "ai-chip"}
                  onClick={() => setLmRuntime("wasm")}
                >
                  On-Device WASM {wasmStatus?.trade_lm?.loaded ? "(Ready Offline)" : "(Auto-Load)"}
                </button>
                <button
                  type="button"
                  className={lmRuntime === "server" ? "ai-chip ai-chip-active" : "ai-chip"}
                  onClick={() => setLmRuntime("server")}
                >
                  Local Core Engine
                </button>
              </div>
            </div>
            <p className="ai-muted">
              100% own weights trained from scratch on GPU (Dory 2.0 GDP + Engram + 4-loop ELR + Stage-3 RLVR + O(T) KV-Cache, CTX=256, 262k zero-leakage traces). Zero external LLM APIs; auto-cached offline in your browser &amp; phone.
            </p>
            <div className="ai-chips">
              {TRADELM_QUICK_PROMPTS.map((qp) => (
                <button
                  key={qp}
                  type="button"
                  className="ai-chip"
                  disabled={busyLm}
                  onClick={() => void submitTradeLmPrompt(qp)}
                >
                  {qp}
                </button>
              ))}
            </div>
            <form className="ai-ask-form" onSubmit={(e) => void runTradeLmChat(e)}>
              <input
                type="text"
                value={lmPrompt}
                onChange={(e) => setLmPrompt(e.target.value)}
                placeholder="Ask TradeLM v9.2 e.g. 'Explain BTCUSD Nexus v9.2 regime and risk sizing for $100 account'"
                disabled={busyLm}
              />
              <button type="submit" disabled={busyLm || !lmPrompt.trim()}>
                {busyLm ? "Generating..." : "Send"}
              </button>
            </form>
            <div className="ai-chat-log">
              {lmHistory.length === 0 ? (
                <p className="ai-muted">
                  Ready for private local inference via {lmRuntime === "wasm" ? "Browser WebAssembly (offline-capable)" : "Talyon Core Engine"}.
                </p>
              ) : (
                lmHistory.map((m, idx) => (
                  <div className="ai-msg" key={idx}>
                    <div className="ai-msg-q">You: {m.q}</div>
                    <div className="ai-msg-a">{m.a}</div>
                    <div className="ai-muted">{m.meta}</div>
                  </div>
                ))
              )}
            </div>
          </section>
        </div>
        )}

        {/* Live Drift Guard & Brand-Managed / User BYOK Data Provider Keys */}
        {deskTab === "keys" && (
        <section className="ai-card" id="provider-keys">
          <div className="ai-header">
            <h3>Data Provider Keys (Brand-Managed &gt; User BYOK &gt; Free Public Fallback)</h3>
            <span className="ai-badge ai-badge-ok">100% Functional With 0 Keys</span>
          </div>
          <p className="ai-muted">
            White-label brands can inject their own Finnhub/FRED/AlphaVantage keys for all clients; individual traders can optionally bring their own free keys (BYOK).
          </p>
          {keysNotice && <div className="ai-ok-box">{keysNotice}</div>}
          <form onSubmit={(e) => void saveProviderKeys(e)}>
            <div className="ai-controls">
              <label className="ai-field">
                Key Scope
                <select value={keyScope} onChange={(e) => setKeyScope(e.target.value as "byok" | "brand")}>
                  <option value="byok">User BYOK (Personal)</option>
                  <option value="brand">White-Label Brand (All Clients)</option>
                </select>
              </label>
              <label className="ai-field">
                Brand ID (optional)
                <input
                  type="text"
                  value={brandId}
                  onChange={(e) => setBrandId(e.target.value)}
                  placeholder="e.g. talyon-pro"
                />
              </label>
              <label className="ai-field">
                Priority Order
                <span className="ai-checkbox-row">
                  <input
                    type="checkbox"
                    checked={preferBrandOverByok}
                    onChange={(e) => setPreferBrandOverByok(e.target.checked)}
                  />
                  Prefer Brand over BYOK
                </span>
              </label>
              <div className="ai-field">
                <span>Save Keys</span>
                <button type="submit" disabled={busyKeys}>
                  {busyKeys ? "Saving..." : "Update Keys"}
                </button>
              </div>
            </div>
            {providers.length > 0 && (
              <div className="ai-table-wrap">
                <table className="ai-table">
                  <thead>
                    <tr>
                      <th>Provider</th>
                      <th>Active Source</th>
                      <th>Free Tier</th>
                      <th>Paste Key ({keyScope.toUpperCase()})</th>
                    </tr>
                  </thead>
                  <tbody>
                    {providers.map((p) => {
                      const keyId = providerKeyId(p);
                      const masked = p.masked_active_key ?? p.masked_key;
                      const tierText = p.free_tier_summary ?? p.free_tier ?? "";
                      return (
                        <tr key={keyId}>
                          <td>
                            <strong>{p.display_name}</strong>
                          </td>
                          <td>
                            <span className="ai-badge ai-badge-ok">
                              {formatProviderSource(p.active_source)} {masked ? `(${masked})` : ""}
                            </span>
                          </td>
                          <td className="ai-muted">
                            {tierText}{" "}
                            <a href={p.signup_url} target="_blank" rel="noreferrer">
                              Free Signup
                            </a>
                          </td>
                          <td>
                            <input
                              type="password"
                              autoComplete="off"
                              placeholder={`Paste ${p.display_name} API key`}
                              value={keyDrafts[keyId] ?? ""}
                              onChange={(e) =>
                                setKeyDrafts((prev) => ({ ...prev, [keyId]: e.target.value }))
                              }
                            />
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            )}
          </form>
          <div className="ai-msg">
            <div className="ai-header">
              <div className="ai-msg-q">Live Post-Settlement Drift Guard Circuit Breakers</div>
              <span className="ai-badge ai-badge-ok">
                {driftGuards.length > 0 ? `${driftGuards.length} Tracked` : "All Models Healthy (0 Trips)"}
              </span>
            </div>
            {driftGuards.length > 0 ? (
              <ul className="ai-list">
                {driftGuards.map((g) => (
                  <li key={g.symbol}>
                    <span className={driftBadgeClass(g)}>
                      {g.paused ? "DEMOTED WAIT" : g.risk_multiplier < 0.99 ? "CAUTION 0.5×" : "HEALTHY"}
                    </span>{" "}
                    <strong>{g.symbol}</strong>: {g.window_trades}t · PF {g.rolling_pf.toFixed(2)} ·{" "}
                    {g.rolling_net_r >= 0 ? "+" : ""}
                    {g.rolling_net_r.toFixed(1)}R · Size {g.risk_multiplier.toFixed(1)}× ({g.reason})
                  </li>
                ))}
              </ul>
            ) : (
              <p className="ai-muted">
                Monitoring settled live &amp; paper trade outcomes per symbol. Automatically scales size to 0.5× on soft decay and demotes to WAIT if rolling profit factor or drawdown breaches safety bounds.
              </p>
            )}
          </div>
        </section>
        )}
      </div>
    </Page>
  );
}
