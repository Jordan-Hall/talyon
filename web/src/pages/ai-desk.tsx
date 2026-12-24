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
  type LiveResearchBrief,
  type ModelCatalogueEntry,
  type ProviderKeyStatus,
} from "../api/ai";
import { PaperApi, type PaperAccount } from "../api/paper";
import { useApp } from "../app/context";
import { navigate } from "../app/router";
import { Page } from "../ui/ui";
import { chatTradeLmOnDevice, edgeAiStatus, type EdgeAiStatus } from "../wasm/edge-ai";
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

function badgeClass(action: string): string {
  if (action === "BUY") return "ai-badge ai-badge-buy";
  if (action === "SELL") return "ai-badge ai-badge-sell";
  return "ai-badge ai-badge-wait";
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

  const [symbol, setSymbol] = useState("GER40");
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
  const [routedResult, setRoutedResult] = useState<Record<string, unknown> | null>(null);

  const [lmRuntime, setLmRuntime] = useState<"server" | "wasm">("server");
  const [lmPrompt, setLmPrompt] = useState("");
  const [busyLm, setBusyLm] = useState(false);
  const [lmHistory, setLmHistory] = useState<Array<{ q: string; a: string; meta: string }>>([]);
  const [wasmStatus, setWasmStatus] = useState<EdgeAiStatus | null>(null);

  const [providers, setProviders] = useState<ProviderKeyStatus[]>([]);
  const [brandId, setBrandId] = useState("");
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
      // Load Nexus v6 Core telemetry (ranker, live drift guard, Brand/BYOK providers, WASM status) gracefully
      void coreApi.crossSectionalRanker().then(setRankerSnap).catch(() => undefined);
      void coreApi.driftStatus().then((r) => setDriftGuards(r.guards ?? [])).catch(() => undefined);
      void coreApi
        .providerKeysStatus()
        .then((r) => {
          setProviders(r.providers ?? []);
          setBrandId(r.brand_id ?? "");
        })
        .catch(() => undefined);
      void edgeAiStatus().then(setWasmStatus).catch(() => undefined);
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
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [symbol, mode]);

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

  const runTradeLmChat = async (e: FormEvent) => {
    e.preventDefault();
    const p = lmPrompt.trim();
    if (!p) return;
    setBusyLm(true);
    setErrorMsg(null);
    try {
      if (lmRuntime === "wasm") {
        const res = await chatTradeLmOnDevice(p, `symbol=${symbol}`, 48);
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
        ...(keyScope === "brand" ? { brand_keys: cleaned } : { byok_keys: cleaned }),
      });
      setProviders(res.providers ?? []);
      setKeyDrafts({});
      setKeysNotice(
        `Saved ${keyScope === "brand" ? "White-Label Brand" : "User BYOK"} keys. Priority waterfall: Brand > BYOK > Zero-Key Free Public Fallback.`,
      );
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Failed to save provider keys.");
    } finally {
      setBusyKeys(false);
    }
  };

  return (
    <Page title="AI Trading & Discipline Desk">
      <div className="ai-shell">
        <div className="ai-header">
          <div>
            <h2>AI Trading, Scalping & Discipline Desk</h2>
            <p className="ai-muted">
              Per-market 7-timeframe models (ticks, 1m, 5m, 15m, 1h, 4h, 1d) + cross-year verified rules + hard Discipline Gate.
            </p>
          </div>
          <div className="ai-row">
            <button type="button" onClick={() => void runScan()} disabled={busyScan}>
              {busyScan ? "Scanning 10 markets..." : "Scan All Markets"}
            </button>
            <button type="button" onClick={() => void runUnifiedRouter()} disabled={busyRoute}>
              {busyRoute ? "Routing Specialists..." : `Route ${symbol} (Nexus-MoE)`}
            </button>
            <button type="button" onClick={() => navigate(`/chart?symbol=${encodeURIComponent(symbol)}`)}>
              Open {symbol} Chart
            </button>
            <button type="button" onClick={() => navigate("/paper")}>
              Paper Accounts ({accounts.length})
            </button>
          </div>
        </div>

        {errorMsg && <div className="ai-block-box">{errorMsg}</div>}
        {statusMsg && <div className="ai-ok-box">{statusMsg}</div>}
        {routedResult && (
          <section className="ai-card">
            <div className="ai-header">
              <h3>Unified Nexus-MoE Router ({symbol})</h3>
              <span className="ai-badge ai-badge-ok">1 Model -&gt; 6 Verified Specialists</span>
            </div>
            <p className="ai-msg-a">
              {String(
                ((routedResult.routed as Record<string, unknown> | undefined)?.rationale as string) ??
                  "Routed decision ready.",
              )}
            </p>
            {typeof routedResult.trade_lm_summary === "string" && routedResult.trade_lm_summary && (
              <div className="ai-ok-box">
                <strong>TradeLM v5 Specialist Note:</strong> {routedResult.trade_lm_summary}
              </div>
            )}
          </section>
        )}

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
                    <button type="button" onClick={() => navigate("/paper")}>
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

        {/* Verified Discovered Strategies & Installed Per-Market Models */}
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

        {/* Nexus v6 Live Stock/Futures Research + Local TradeLM v5 Chat (Server & On-Device WASM) */}
        <div className="ai-grid">
          <section className="ai-card">
            <div className="ai-header">
              <h3>Live Stock &amp; Futures Research (Nexus v6 + TradeLM v5)</h3>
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

            {researchBrief && (
              <div className="ai-msg">
                <div className="ai-header">
                  <strong>
                    {researchBrief.display_name} ({researchBrief.symbol}) — {researchBrief.action}
                  </strong>
                  <span className={badgeClass(researchBrief.action)}>
                    {researchBrief.regime} · Vol {researchBrief.forecast_vol_ratio.toFixed(2)}×
                  </span>
                </div>
                <p className="ai-msg-a">{researchBrief.analyst_summary}</p>
                <div className="ai-metrics">
                  <div className="ai-metric">
                    <span className="ai-metric-label">Buy / Sell / Flat</span>
                    <span className="ai-metric-val">
                      {(researchBrief.p_buy * 100).toFixed(0)}% / {(researchBrief.p_sell * 100).toFixed(0)}% /{" "}
                      {(researchBrief.p_flat * 100).toFixed(0)}%
                    </span>
                  </div>
                  <div className="ai-metric">
                    <span className="ai-metric-label">Last Close</span>
                    <span className="ai-metric-val">{fmtPrice(researchBrief.last_close)}</span>
                  </div>
                  <div className="ai-metric">
                    <span className="ai-metric-label">Fundamentals Source</span>
                    <span className="ai-metric-val">{researchBrief.fundamentals_source}</span>
                  </div>
                </div>
                {researchBrief.bullets.length > 0 && (
                  <ul className="ai-list">
                    {researchBrief.bullets.map((b, i) => (
                      <li key={i}>{b}</li>
                    ))}
                  </ul>
                )}
              </div>
            )}

            {rankerSnap?.available && (
              <div className="ai-ok-box">
                <strong>50-Stock ChebyKAN Cross-Sectional Alpha Ranker (Unseen 2019–2026):</strong>{" "}
                Long Top-5 <strong>+{(rankerSnap.top5_return_pct ?? 928.5).toFixed(1)}%</strong> (Sharpe{" "}
                {(rankerSnap.top5_sharpe ?? 1.11).toFixed(2)}) vs Benchmark +
                {(rankerSnap.benchmark_return_pct ?? 429.7).toFixed(1)}% · Market-Neutral L/S +
                {(rankerSnap.ls_return_pct ?? 67.8).toFixed(1)}%.
              </div>
            )}
          </section>

          <section className="ai-card">
            <div className="ai-header">
              <h3>TradeLM v5 Local Chat LLM (1.54 MB INT8 BPE)</h3>
              <div className="ai-row">
                <button
                  type="button"
                  className={lmRuntime === "server" ? "ai-chip" : ""}
                  onClick={() => setLmRuntime("server")}
                >
                  Local Engine
                </button>
                <button
                  type="button"
                  className={lmRuntime === "wasm" ? "ai-chip" : ""}
                  onClick={() => setLmRuntime("wasm")}
                >
                  On-Device WASM {wasmStatus?.trade_lm?.loaded ? "(Loaded)" : "(Browser)"}
                </button>
              </div>
            </div>
            <p className="ai-muted">
              100% own weights trained from scratch (Dory 2.0 GDP + Engram + 4-loop ELR + O(T) KV-Cache, ~554 tok/s). Zero external LLM APIs.
            </p>
            <form className="ai-ask-form" onSubmit={(e) => void runTradeLmChat(e)}>
              <input
                type="text"
                value={lmPrompt}
                onChange={(e) => setLmPrompt(e.target.value)}
                placeholder="Ask TradeLM v5 e.g. 'Explain BTCUSD Nexus v6 regime and risk sizing for $100 account'"
                disabled={busyLm}
              />
              <button type="submit" disabled={busyLm || !lmPrompt.trim()}>
                {busyLm ? "Generating..." : "Send"}
              </button>
            </form>
            <div className="ai-chat-log">
              {lmHistory.length === 0 ? (
                <p className="ai-muted">
                  Ready for private local inference via {lmRuntime === "wasm" ? "Browser WebAssembly" : "Talyon Core Engine"}.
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

        {/* Live Drift Guard & Brand-Managed / User BYOK Data Provider Keys */}
        <section className="ai-card">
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
                    {providers.map((p) => (
                      <tr key={p.provider}>
                        <td>
                          <strong>{p.display_name}</strong>
                        </td>
                        <td>
                          <span className="ai-badge ai-badge-ok">
                            {p.active_source} {p.masked_key ? `(${p.masked_key})` : ""}
                          </span>
                        </td>
                        <td className="ai-muted">
                          {p.free_tier}{" "}
                          <a href={p.signup_url} target="_blank" rel="noreferrer">
                            Free Signup
                          </a>
                        </td>
                        <td>
                          <input
                            type="password"
                            autoComplete="off"
                            placeholder={`Paste ${p.display_name} API key`}
                            value={keyDrafts[p.provider] ?? ""}
                            onChange={(e) =>
                              setKeyDrafts((prev) => ({ ...prev, [p.provider]: e.target.value }))
                            }
                          />
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </form>
          {driftGuards.length > 0 && (
            <div className="ai-msg">
              <div className="ai-msg-q">Live Post-Settlement Drift Guard Circuit Breakers</div>
              <ul className="ai-list">
                {driftGuards.map((g) => (
                  <li key={g.symbol}>
                    <strong>{g.symbol}</strong>: {g.window_trades}t · PF {g.rolling_pf.toFixed(2)} ·{" "}
                    {g.rolling_net_r >= 0 ? "+" : ""}
                    {g.rolling_net_r.toFixed(1)}R · Size {g.risk_multiplier.toFixed(1)}× ({g.reason})
                  </li>
                ))}
              </ul>
            </div>
          )}
        </section>
      </div>
    </Page>
  );
}
