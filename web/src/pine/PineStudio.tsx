import { useEffect, useMemo, useState } from "react";
import type { Hub } from "../api/hub";
import { Markup, type Script } from "../api/markup";
import type { CandleBar } from "../chart/chart-math";
import type { PineVisualOverlay } from "../chart/UnifiedChart";
import type { SavedPineChartScript } from "../chart/workspace";
import { ExcursionDiagnosticsPanel, type ExcursionSummary } from "./BacktestDiagnosticsPanels";
import "./pine-studio.css";

const DEFAULT_PINE = `//@version=5
strategy("EMA Crossover ATR", overlay=true, initial_capital=10000, default_qty_type=strategy.fixed, default_qty_value=1)

fastLen = input.int(9, "Fast EMA", minval=2, maxval=200)
slowLen = input.int(21, "Slow EMA", minval=5, maxval=500)
atrLen  = input.int(14, "ATR Length", minval=2, maxval=100)
slMult  = input.float(1.5, "Stop ATR Multiple", minval=0.5, maxval=10.0)
tpMult  = input.float(3.0, "Target ATR Multiple", minval=0.5, maxval=20.0)

fast = ta.ema(close, fastLen)
slow = ta.ema(close, slowLen)
atrVal = ta.atr(atrLen)

plot(fast, "Fast EMA", color=color.blue, linewidth=2)
plot(slow, "Slow EMA", color=color.orange, linewidth=2)

if ta.crossover(fast, slow)
    strategy.entry("Long", strategy.long)
    strategy.exit("Long Exit", "Long", stop=close - atrVal * slMult, limit=close + atrVal * tpMult)

if ta.crossunder(fast, slow)
    strategy.entry("Short", strategy.short)
    strategy.exit("Short Exit", "Short", stop=close + atrVal * slMult, limit=close - atrVal * tpMult)
`;

interface PineInputSpec {
  name: string;
  kind: string;
  default: unknown;
  value: unknown;
  options?: string[];
}

const PINE_AI_CHIPS: Array<{ label: string; prompt: string }> = [
  { label: "BOS breakout + strong close", prompt: "BOS breakout 20 bars with strong close, London session and 2.5R target" },
  { label: "Liquidity sweep + H1 trend", prompt: "Liquidity sweep 20 bar reversal with H1 trend filter and 2.5R target" },
  { label: "EMA 9/21 + VWAP", prompt: "EMA 9 and 21 crossover strategy with VWAP confirmation, 1.5 ATR stop and 3R target" },
  { label: "Multi-EMA + VWAP indicator", prompt: "Chart indicator plotting EMA 20, 50, 200, VWAP and 20 bar levels" },
  { label: "BB/KC squeeze", prompt: "Bollinger Keltner squeeze breakout strategy with 1.5 ATR stop and 3R target" },
  { label: "SuperTrend + 200 EMA", prompt: "SuperTrend factor 3 ATR 10 trend follower above 200 EMA" },
];

export function PineStudioDock({
  hub,
  symbol,
  timeframe,
  bars,
  defaultOpen = false,
  startTab,
  onInstalled,
  savedScripts = [],
  editingScript = null,
  onClearEditing,
  onOverlay,
  onSaveScript,
  onToggleScript,
  onRemoveScript,
  onClearOverlays,
}: {
  hub: Hub;
  symbol: string;
  timeframe: string;
  bars: CandleBar[];
  defaultOpen?: boolean;
  /** Where to open. */
  startTab?: "editor" | "marketplace" | undefined;
  /** A marketplace script was installed or removed. */
  onInstalled?: (() => void) | undefined;
  savedScripts?: SavedPineChartScript[];
  editingScript?: SavedPineChartScript | null;
  onClearEditing?: () => void;
  onOverlay?: (overlay: PineVisualOverlay) => void;
  onSaveScript?: (script: SavedPineChartScript) => void;
  onToggleScript?: (id: string) => void;
  onRemoveScript?: (id: string) => void;
  onClearOverlays?: () => void;
}) {
  const api = useMemo(() => new Markup(hub), [hub]);
  const [open, setOpen] = useState(defaultOpen);
  const [tab, setTab] = useState<"tester" | "editor" | "marketplace">(startTab ?? "editor");
  const [editingId, setEditingId] = useState<string | null>(null);
  const [source, setSource] = useState(DEFAULT_PINE);
  const [aiPrompt, setAiPrompt] = useState("");
  const [aiSummary, setAiSummary] = useState<string[]>([]);
  const [aiBusy, setAiBusy] = useState(false);
  const [aiEditCurrent, setAiEditCurrent] = useState(false);
  const [aiOpen, setAiOpen] = useState(false);
  const [aiProvider, setAiProvider] = useState<string>(() => localStorage.getItem("gd_ai_provider") || "builtin");
  const [aiModel, setAiModel] = useState<string>(() => localStorage.getItem("gd_ai_model") || "");
  const [aiBaseUrl, setAiBaseUrl] = useState<string>(() => localStorage.getItem("gd_ai_base_url") || "");
  const [aiApiKey, setAiApiKey] = useState<string>(() => localStorage.getItem("gd_ai_api_key") || "");
  const [aiTestMsg, setAiTestMsg] = useState<string | null>(null);
  const [realTickMode, setRealTickMode] = useState(true);
  const [initialCapital, setInitialCapital] = useState(10_000);
  const [spread, setSpread] = useState(0.25);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [inputs, setInputs] = useState<PineInputSpec[]>([]);
  const [inputVals, setInputVals] = useState<Record<string, unknown>>({});
  const [report, setReport] = useState<Record<string, unknown> | null>(null);
  const [excursions, setExcursions] = useState<ExcursionSummary | null>(null);
  const [repaints, setRepaints] = useState<string[]>([]);
  const [market, setMarket] = useState<Script[]>([]);
  const [marketQuery, setMarketQuery] = useState("");
  const [verifiedOnly, setVerifiedOnly] = useState(false);
  const [pubName, setPubName] = useState("My Pine Strategy");
  const [pubTier, setPubTier] = useState<"open" | "protected" | "paid">("open");
  const [pubNotice, setPubNotice] = useState<string | null>(null);

  useEffect(() => {
    if (!editingScript) return;
    setEditingId(editingScript.id);
    setSource(editingScript.source);
    setInputVals(editingScript.inputs ?? {});
    setPubName(editingScript.title);
    setTab("editor");
    setOpen(true);
    setError(null);
    setPubNotice(null);
  }, [editingScript]);

  const [marketTurn, setMarketTurn] = useState(0);
  useEffect(() => {
    if (!open || tab !== "marketplace") return;
    void api
      .marketplace({ q: marketQuery, verified_only: verifiedOnly, sort: "trending" })
      .then(setMarket)
      .catch(() => {});
  }, [api, open, tab, marketQuery, verifiedOnly, marketTurn]);
  async function installFromMarket(s: Script) {
    setError(null);
    setPubNotice(null);
    try {
      if (!s.installed && !s.entitled && s.trial_days > 0) await api.startScriptTrial(s.id);
      await api.installScript(s.id, !s.installed);
      setPubNotice(s.installed ? `${s.name} is off your charts.` : `${s.name} is on your charts.`);
      setMarketTurn((n) => n + 1);
      onInstalled?.();
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }

  function currentAiPayload() {
    if (aiProvider === "builtin") return undefined;
    if (aiProvider === "custom" && !aiBaseUrl.trim()) return undefined;
    if (aiProvider !== "custom" && !aiApiKey.trim()) return undefined;
    return { provider: aiProvider, model: aiModel.trim(), base_url: aiBaseUrl.trim(), api_key: aiApiKey.trim() };
  }

  function saveAiSettings(p = aiProvider, m = aiModel, u = aiBaseUrl, k = aiApiKey) {
    localStorage.setItem("gd_ai_provider", p);
    localStorage.setItem("gd_ai_model", m.trim());
    localStorage.setItem("gd_ai_base_url", u.trim());
    localStorage.setItem("gd_ai_api_key", k.trim());
  }

  async function testAiProvider() {
    saveAiSettings();
    setAiTestMsg("Testing…");
    try {
      const res = (await hub.call("/v1/trading/core/ai/test", (v) => v as Record<string, unknown>, {
        method: "POST",
        body: { provider: aiProvider, model: aiModel.trim(), base_url: aiBaseUrl.trim(), api_key: aiApiKey.trim() },
      })) as { ok?: boolean; latency_ms?: number; model?: string; error?: string };
      setAiTestMsg(res.ok ? `Connected (${res.latency_ms ?? 0} ms) · ${res.model ?? ""}` : `Failed: ${res.error ?? "check key/URL"}`);
    } catch (e: unknown) {
      setAiTestMsg(`Failed: ${e instanceof Error ? e.message : String(e)}`);
    }
  }

  async function generatePine(promptOverride?: string) {
    const prompt = (promptOverride ?? aiPrompt).trim();
    if (!prompt) return;
    setAiBusy(true);
    setError(null);
    try {
      const body: Record<string, unknown> = { prompt };
      if (aiEditCurrent && source.trim()) body.current_source = source;
      const ai = currentAiPayload();
      if (ai) body.ai = ai;
      let res: { source?: string; title?: string; summary?: string[]; engine?: string; fallback_reason?: string };
      if (ai) {
        try {
          res = (await hub.call("/v1/trading/core/pine/generate", (v) => v as Record<string, unknown>, {
            method: "POST",
            body,
          })) as typeof res;
        } catch {
          res = (await hub.call("/v1/pine/generate", (v) => v as Record<string, unknown>, {
            method: "POST",
            body: { prompt, current_source: aiEditCurrent && source.trim() ? source : undefined },
          })) as typeof res;
        }
      } else {
        res = (await hub.call("/v1/pine/generate", (v) => v as Record<string, unknown>, {
          method: "POST",
          body: { prompt, current_source: aiEditCurrent && source.trim() ? source : undefined },
        })) as typeof res;
      }
      if (typeof res.source === "string" && res.source.trim().length > 0) {
        setSource(res.source);
        if (res.title) setPubName(res.title);
        const lines = Array.isArray(res.summary) ? [...res.summary] : [];
        if (res.fallback_reason) lines.push(`Fell back to offline composer (${res.fallback_reason})`);
        setAiSummary(lines);
        setTab("editor");
      }
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setAiBusy(false);
    }
  }

  function extractOverlay(chart: Record<string, unknown>): PineVisualOverlay {
    return {
      title: String(chart.title ?? "Pine Script"),
      overlay: chart.overlay !== false,
      plots: Array.isArray(chart.plots) ? (chart.plots as PineVisualOverlay["plots"]) : [],
      shapes: Array.isArray(chart.shapes) ? (chart.shapes as PineVisualOverlay["shapes"]) : [],
      hlines: Array.isArray(chart.hlines) ? (chart.hlines as PineVisualOverlay["hlines"]) : [],
      bgcolors: Array.isArray(chart.bgcolors) ? (chart.bgcolors as PineVisualOverlay["bgcolors"]) : [],
      barcolors: Array.isArray(chart.barcolors) ? (chart.barcolors as PineVisualOverlay["barcolors"]) : [],
      lines: Array.isArray(chart.lines) ? (chart.lines as PineVisualOverlay["lines"]) : [],
      boxes: Array.isArray(chart.boxes) ? (chart.boxes as PineVisualOverlay["boxes"]) : [],
      labels: Array.isArray(chart.labels) ? (chart.labels as PineVisualOverlay["labels"]) : [],
      tables: Array.isArray(chart.tables) ? (chart.tables as PineVisualOverlay["tables"]) : [],
    };
  }

  async function applyToChart() {
    setBusy(true);
    setError(null);
    setPubNotice(null);
    try {
      const body = {
        source,
        symbol,
        tf: timeframe,
        bars: bars.map((b) => ({ time: b.time, open: b.open, high: b.high, low: b.low, close: b.close, volume: b.volume ?? 0 })),
        inputs: inputVals,
      };
      const chart = (await hub.call("/v1/pine/run", (v) => v as Record<string, unknown>, {
        method: "POST",
        body,
      })) as Record<string, unknown>;
      if (chart.error && typeof chart.error === "object") {
        const err = chart.error as { line?: number; message?: string };
        setError(err.line ? `Line ${err.line}: ${err.message}` : (err.message ?? "Compile error"));
        return;
      }
      if (Array.isArray(chart.inputs)) setInputs(chart.inputs as PineInputSpec[]);
      if (Array.isArray(chart.repaint_warnings)) setRepaints(chart.repaint_warnings as string[]);
      const ov = extractOverlay(chart);
      onOverlay?.(ov);
      const scriptId =
        editingId ??
        `pine-${ov.title.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || Date.now().toString(36)}`;
      setEditingId(scriptId);
      onSaveScript?.({
        id: scriptId,
        title: ov.title,
        source,
        inputs: inputVals,
        enabled: true,
        overlay: ov.overlay,
      });
      setPubNotice(`${editingId ? "Updated" : "Added"} "${ov.title}" on ${symbol} ${timeframe} ${ov.overlay ? "chart" : "indicator pane"} (synced across devices).`);
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  async function deployLiveStrategy() {
    setBusy(true);
    setError(null);
    setPubNotice(null);
    try {
      // First compile-check & verify script via /pine/run
      const check = (await hub.call("/v1/pine/run", (v) => v as Record<string, unknown>, {
        method: "POST",
        body: {
          source,
          symbol,
          tf: timeframe,
          bars: bars.slice(-60).map((b) => ({ time: b.time, open: b.open, high: b.high, low: b.low, close: b.close, volume: b.volume ?? 0 })),
          inputs: inputVals,
        },
      })) as Record<string, unknown>;
      if (check.error && typeof check.error === "object") {
        const err = check.error as { line?: number; message?: string };
        setError(err.line ? `Line ${err.line}: ${err.message}` : (err.message ?? "Compile error"));
        return;
      }
      if (check.is_strategy !== true) {
        setError("This script is a chart indicator (not a strategy(...)). Use Apply to Chart for indicators, or add strategy(...) + strategy.entry(...) to deploy live.");
        return;
      }
      const settings = (await hub.call("/v1/trading/core/settings", (v) => v as Record<string, unknown>)) as Record<string, unknown>;
      const existing = Array.isArray(settings.strategies) ? (settings.strategies as Record<string, unknown>[]) : [];
      const title = String(check.title ?? pubName ?? "Pine Strategy").trim() || "Pine Strategy";
      const id = `pine-${Date.now().toString(36)}`;
      const newStrategy: Record<string, unknown> = {
        id,
        name: title.slice(0, 60),
        enabled: true,
        alert: true,
        symbols: [symbol],
        timeframe,
        risk_pct: 0.5,
        tp_r: 2.0,
        stop: { mode: "last_swing", pad_atr: 0.25 },
        entry: { kind: "pine", source, inputs: inputVals },
      };
      const syms = Array.isArray(settings.symbols) ? [...(settings.symbols as string[])] : [];
      if (!syms.includes(symbol)) syms.push(symbol);
      await hub.call("/v1/trading/core/settings", (v) => v as Record<string, unknown>, {
        method: "PUT",
        body: { ...settings, symbols: syms, strategies: [...existing, newStrategy] },
      });
      setPubNotice(`Deployed "${title}" as a live custom Pine strategy on ${symbol} ${timeframe} (Alert mode).`);
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  async function runBacktest() {
    setBusy(true);
    setError(null);
    try {
      // Save or run via hub's trading core proxy if connected; fallback to saving a private draft & running on hub
      const body = {
        source,
        symbol,
        tf: timeframe,
        bars: bars.map((b) => ({ time: b.time, open: b.open, high: b.high, low: b.low, close: b.close, volume: b.volume ?? 0 })),
        inputs: inputVals,
        mode: realTickMode ? "real_ticks" : "trading_view",
        initial_capital: initialCapital,
        spread,
      };
      const res = (await hub.call("/v1/pine/backtest", (v) => v as Record<string, unknown>, {
        method: "POST",
        body,
      })) as { chart?: Record<string, unknown>; report?: Record<string, unknown> | null; excursions?: ExcursionSummary | null };
      const chart = res.chart ?? {};
      if (chart.error && typeof chart.error === "object") {
        const err = chart.error as { line?: number; message?: string };
        setError(err.line ? `Line ${err.line}: ${err.message}` : (err.message ?? "Compile error"));
        return;
      }
      if (Array.isArray(chart.inputs)) setInputs(chart.inputs as PineInputSpec[]);
      if (Array.isArray(chart.repaint_warnings)) setRepaints(chart.repaint_warnings as string[]);
      setReport(res.report ?? null);
      setExcursions(res.excursions ?? null);
      onOverlay?.(extractOverlay(chart));
      setTab("tester");
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  async function publishScript() {
    setBusy(true);
    setError(null);
    setPubNotice(null);
    try {
      await api.saveScript(null, {
        name: pubName.trim() || "Pine Strategy",
        description: `Pine Script v5 on ${symbol} ${timeframe}`,
        source,
        visibility: "brand",
        language: "pine",
        access_tier: pubTier,
        category: "Trend",
      });
      setPubNotice("Published to Marketplace.");
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="pine-dock">
      <div className="pine-head">
        <div className="pine-head-left">
          <button type="button" onClick={() => setOpen((v) => !v)}>
            {open ? "▾ Hide Pine Studio" : "▸ Pine Script Studio & Marketplace"}
          </button>
          {open && (
            <div role="tablist" className="pine-tabs">
              <button type="button" aria-pressed={tab === "tester"} onClick={() => setTab("tester")}>Backtest</button>
              <button type="button" aria-pressed={tab === "editor"} onClick={() => setTab("editor")}>Script &amp; Inputs</button>
              <button type="button" aria-pressed={tab === "marketplace"} onClick={() => setTab("marketplace")}>Marketplace</button>
            </div>
          )}
        </div>
        {open && (
          <div className="pine-row">
            <button type="button" className="primary" disabled={busy} onClick={() => void applyToChart()} title="Compile and add/update this Pine script directly on the chart">
              {busy ? "Compiling…" : editingId ? "Update on chart" : "+ Add to chart"}
            </button>
            {editingId && (
              <button
                type="button"
                disabled={busy}
                onClick={() => {
                  setEditingId(null);
                  onClearEditing?.();
                }}
                title="Start a separate new script instead of updating this one"
              >
                New script
              </button>
            )}
            <button type="button" disabled={busy} onClick={runBacktest}>
              {busy ? "Testing…" : "▶ Backtest"}
            </button>
            <button type="button" disabled={busy} onClick={() => void deployLiveStrategy()} title="Deploy custom Pine strategy live on Alert mode">
              Deploy Live (Alert)
            </button>
            {onClearOverlays && (
              <button type="button" disabled={busy} onClick={onClearOverlays} title="Hide all custom Pine chart overlays">
                Hide all
              </button>
            )}
          </div>
        )}
      </div>

      {open && error && <p role="alert" className="pine-alert-err">▲ {error}</p>}
      {open && pubNotice && <p className="pine-alert-ok">● {pubNotice}</p>}

      {open && savedScripts.length > 0 && (
        <div className="pine-chips" aria-label="Saved custom Pine charts (synced across devices)">
          {savedScripts.map((sc) => (
            <span key={sc.id} className="pine-row">
              <button
                type="button"
                className="pine-chip"
                aria-pressed={sc.enabled}
                onClick={() => onToggleScript?.(sc.id)}
                title={sc.enabled ? "Click to toggle OFF on chart (kept saved)" : "Click to toggle ON on chart"}
              >
                {sc.enabled ? "● " : "○ "}
                {sc.title}
                {sc.overlay ? "" : " (pane)"}
              </button>
              <button
                type="button"
                className="pine-chip"
                onClick={() => {
                  setEditingId(sc.id);
                  setSource(sc.source);
                  setInputVals(sc.inputs ?? {});
                  setPubName(sc.title);
                  setTab("editor");
                }}
                title="Modify script code & inputs"
              >
                Edit
              </button>
              <button
                type="button"
                className="pine-chip"
                onClick={() => onRemoveScript?.(sc.id)}
                title="Remove saved chart script"
                aria-label={`Remove ${sc.title}`}
              >
                ×
              </button>
            </span>
          ))}
        </div>
      )}

      {open && tab === "editor" && (
        <div className="pine-body">
          <div className="pine-ai-box">
            <div className="pine-row">
              <input
                value={aiPrompt}
                onChange={(e) => setAiPrompt(e.target.value)}
                onKeyDown={(e) => { if (e.key === "Enter") void generatePine(); }}
                placeholder="Describe a Pine strategy or chart indicator (e.g. BOS breakout + strong close, or EMA 20/50 + VWAP indicator)…"
                className="pine-grow"
                aria-label="Pine strategy prompt"
              />
              <button type="button" className="primary" disabled={aiBusy || !aiPrompt.trim()} onClick={() => void generatePine()}>
                {aiBusy ? "Composing…" : aiEditCurrent ? "Edit Pine" : "Generate Pine"}
              </button>
              <button type="button" className="pine-chip" onClick={() => setAiOpen((v) => !v)}>
                {aiOpen ? "Hide engine" : `Engine: ${aiProvider}`}
              </button>
            </div>
            <label className="pine-check">
              <input type="checkbox" checked={aiEditCurrent} onChange={(e) => setAiEditCurrent(e.target.checked)} />
              Edit open script iteratively
            </label>
            {aiOpen && (
              <div className="pine-ai-settings">
                <div className="pine-row">
                  <select value={aiProvider} onChange={(e) => { setAiProvider(e.target.value); saveAiSettings(e.target.value); setAiTestMsg(null); }}>
                    <option value="builtin">Built-in Offline ($0)</option>
                    <option value="openai">OpenAI (BYOK)</option>
                    <option value="anthropic">Anthropic Claude (BYOK)</option>
                    <option value="gemini">Google Gemini (BYOK)</option>
                    <option value="custom">Custom / Local Server (Ollama · OpenRouter · Inkling 2 Mini)</option>
                  </select>
                  {aiProvider !== "builtin" && (
                    <>
                      <input value={aiModel} onChange={(e) => { setAiModel(e.target.value); saveAiSettings(aiProvider, e.target.value); }} placeholder="Model (blank = default)" className="pine-grow" />
                      {aiProvider === "custom" && (
                        <input value={aiBaseUrl} onChange={(e) => { setAiBaseUrl(e.target.value); saveAiSettings(aiProvider, aiModel, e.target.value); }} placeholder="http://127.0.0.1:11434/v1" className="pine-grow" />
                      )}
                      <input type="password" value={aiApiKey} onChange={(e) => { setAiApiKey(e.target.value); saveAiSettings(aiProvider, aiModel, aiBaseUrl, e.target.value); }} placeholder={aiProvider === "custom" ? "API key (optional)" : "API key (stored locally)"} className="pine-grow" />
                      <button type="button" onClick={() => void testAiProvider()}>Test</button>
                    </>
                  )}
                </div>
                {aiTestMsg && <div>{aiTestMsg}</div>}
              </div>
            )}
            <div className="pine-note">
              Educational &amp; testing tool only — not financial advice. Backtests and generated scripts can contain errors; always verify with your own risk controls.
            </div>
            <div className="pine-chips">
              {PINE_AI_CHIPS.map((c) => (
                <button
                  key={c.label}
                  type="button"
                  className="pine-chip"
                  disabled={aiBusy}
                  onClick={() => { setAiPrompt(c.prompt); void generatePine(c.prompt); }}
                >
                  {c.label}
                </button>
              ))}
            </div>
            {aiSummary.length > 0 && (
              <ul className="pine-summary">
                {aiSummary.map((line, i) => <li key={i}>{line}</li>)}
              </ul>
            )}
          </div>
          <textarea
            value={source}
            onChange={(e) => setSource(e.target.value)}
            rows={12}
            className="pine-editor"
            aria-label="Pine Script source"
          />
          {inputs.length > 0 && (
            <div className="pine-inputs">
              {inputs.map((inp) => (
                <label key={inp.name} className="pine-input-field">
                  <span>{inp.name}</span>
                  {inp.kind === "bool" ? (
                    <input
                      type="checkbox"
                      checked={Boolean(inputVals[inp.name] ?? inp.value)}
                      onChange={(e) => setInputVals((m) => ({ ...m, [inp.name]: e.target.checked }))}
                    />
                  ) : (
                    <input
                      type={inp.kind === "int" || inp.kind === "float" ? "number" : "text"}
                      value={String(inputVals[inp.name] ?? inp.value ?? "")}
                      onChange={(e) => {
                        const raw = e.target.value;
                        setInputVals((m) => ({
                          ...m,
                          [inp.name]: inp.kind === "int" || inp.kind === "float" ? Number(raw) : raw,
                        }));
                      }}
                    />
                  )}
                </label>
              ))}
            </div>
          )}
          <div className="pine-row">
            <input value={pubName} onChange={(e) => setPubName(e.target.value)} placeholder="Script name" />
            <select value={pubTier} onChange={(e) => setPubTier(e.target.value as "open" | "protected" | "paid")}>
              <option value="open">Open source</option>
              <option value="protected">Protected IP (closed source)</option>
              <option value="paid">Paid</option>
            </select>
            <button type="button" disabled={busy} onClick={publishScript}>Publish to Marketplace</button>
          </div>
        </div>
      )}

      {open && tab === "tester" && (
        <div className="pine-body">
          <div className="pine-row">
            <button type="button" aria-pressed={realTickMode} onClick={() => setRealTickMode(true)}>Real-Tick Truth</button>
            <button type="button" aria-pressed={!realTickMode} onClick={() => setRealTickMode(false)}>Standard Bar</button>
            <label>Balance <input type="number" className="pine-sm-input" value={initialCapital} onChange={(e) => setInitialCapital(Number(e.target.value) || 10000)} /></label>
            <label>Spread <input type="number" step="0.05" className="pine-xs-input" value={spread} onChange={(e) => setSpread(Number(e.target.value) || 0)} /></label>
            <span>{repaints.length === 0 ? "✓ Non-repainting" : `▲ ${repaints.length} repaint warning(s)`}</span>
          </div>
          {report ? (
            <div className="pine-metrics">
              <div className="pine-metric"><span>Net P&amp;L</span><strong>{Number(report.net_profit ?? 0) >= 0 ? "+" : "\u2212"}{Math.abs(Number(report.net_profit ?? 0)).toFixed(2)} ({Number(report.return_pct ?? 0) >= 0 ? "+" : "\u2212"}{Math.abs(Number(report.return_pct ?? 0)).toFixed(1)}%)</strong></div>
              <div className="pine-metric"><span>Profit factor</span><strong>{Number(report.profit_factor ?? 0).toFixed(2)}</strong></div>
              <div className="pine-metric"><span>Max drawdown</span><strong>{"\u2212"}{Math.abs(Number(report.max_drawdown_pct ?? 0)).toFixed(1)}%</strong></div>
              <div className="pine-metric"><span>Win rate</span><strong>{Number(report.win_rate_pct ?? 0).toFixed(1)}%</strong></div>
              <div className="pine-metric"><span>Sharpe / Sortino</span><strong>{Number(report.sharpe_daily ?? report.sharpe ?? 0).toFixed(2)} / {Number(report.sortino_daily ?? report.sortino ?? 0).toFixed(2)}</strong></div>
              <div className="pine-metric"><span>Trades</span><strong>{Number(report.total_trades ?? 0)}</strong></div>
            </div>
          ) : (
            <p className="muted">Click ▶ Run test to backtest your Pine strategy on {symbol} {timeframe} using {realTickMode ? "Real-Tick Truth" : "Standard Bar"} fills.</p>
          )}
          {excursions && <ExcursionDiagnosticsPanel summary={excursions} />}
        </div>
      )}

      {open && tab === "marketplace" && (
        <div className="pine-body">
          <div className="pine-row">
            <input value={marketQuery} onChange={(e) => setMarketQuery(e.target.value)} placeholder="Search marketplace scripts…" className="pine-grow" />
            <label className="pine-check"><input type="checkbox" checked={verifiedOnly} onChange={(e) => setVerifiedOnly(e.target.checked)} /> Verified backtest only</label>
          </div>
          {market.length === 0 ? (
            <p className="muted">No marketplace scripts match yet.</p>
          ) : (
            <ul className="pine-market-list">
              {market.map((s) => (
                <li key={s.id} className="pine-market-card">
                  <div>
                    <strong>{s.name}</strong> <span className="muted">by {s.owner.name} · {s.language.toUpperCase()} {s.kind} · {s.access_tier}</span>
                    {s.description && <div className="muted">{s.description}</div>}
                    <div className="muted">★ {s.avg_rating.toFixed(1)} ({s.boosts} boosts) · {s.install_count} installs</div>
                  </div>
                  <div className="pine-market-actions">
                    <button type="button" onClick={() => void api.boostScript(s.id, 5)}>▲ Boost</button>
                    <button type="button" onClick={() => void installFromMarket(s)}>
                      {s.installed ? "Remove from charts" : !s.entitled && s.trial_days > 0 ? "Start trial" : "Install"}
                    </button>
                  </div>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </section>
  );
}
