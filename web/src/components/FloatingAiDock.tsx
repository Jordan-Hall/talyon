// Always-available floating Talyon AI button + fast slide-over routed AI drawer.
// Pre-warms on-device WASM Edge AI (Nexus-MoE Router, Nexus v9.2/v10, 5 Non-Decision AI
// guards, TradeLM) and routes seamlessly to Hub POST /v1/ai/route when live server bars
// or news calendar holds are needed.

import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import {
  AI_DISCLAIMER,
  askTalyonAi,
  dispatchAiChartActions,
  getActiveChartContext,
  prewarmTalyonAi,
  subscribeActiveChartContext,
  subscribeOpenFloatingAi,
  type ActiveChartContext,
} from "../ai/talyon-ai";
import {
  speakVoiceReply,
  startVoiceCapture,
  stopVoiceReply,
  voiceCaptureSupported,
  voiceReplySupported,
  type VoiceSession,
} from "../ai/voice";
import type { RoutedAiResponse } from "../api/ai";
import { friendlyError } from "../api/http";
import { siteOf } from "../api/types";
import { useApp } from "../app/context";
import { Link, type Route } from "../app/router";
import { useDeskLive } from "../trading/desk";
import "./FloatingAiDock.css";

const QUICK_SYMBOLS = [
  "XAUUSD",
  "BTCUSD",
  "ETHUSD",
  "EURUSD",
  "GBPUSD",
  "USDJPY",
  "GBPJPY",
  "AUDUSD",
  "NAS100",
  "SPX500",
  "GER40",
];

const TIMEFRAMES = ["M5", "M15", "H1", "D1"] as const;

function readInitialSymbol(): string {
  try {
    const q = new URLSearchParams(window.location.search).get("symbol")?.trim().toUpperCase();
    if (q) return q;
    const saved = window.localStorage.getItem("gd.chart.symbol")?.trim().toUpperCase();
    if (saved) return saved;
  } catch {
    // Ignore storage access errors.
  }
  return "XAUUSD";
}

function formatNum(v: number): string {
  if (!Number.isFinite(v) || v === 0) return "—";
  if (v >= 500) return v.toFixed(2);
  if (v >= 20) return v.toFixed(3);
  return v.toFixed(5);
}

function actionGlyph(action: string): string {
  const up = action.toUpperCase();
  if (up === "BUY") return "▲ BUY";
  if (up === "SELL") return "▼ SELL";
  return "● WAIT";
}

function actionClass(action: string): string {
  const up = action.toUpperCase();
  if (up === "BUY") return "ai-action-badge is-buy";
  if (up === "SELL") return "ai-action-badge is-sell";
  return "ai-action-badge is-wait";
}

function marginClass(status: string): string {
  if (status === "BLOCKED") return "ai-margin-pill is-blocked";
  if (status === "CAUTION") return "ai-margin-pill is-caution";
  return "ai-margin-pill";
}

interface Exchange {
  id: number;
  prompt: string;
  response: RoutedAiResponse;
}

export function FloatingAiDock({ route }: { route: Route }) {
  const { hub, user, brand } = useApp();
  const { state: live } = useDeskLive();
  const aiLabel = `${siteOf(brand).name} AI`;

  const [open, setOpen] = useState(false);
  const [edgeReady, setEdgeReady] = useState(false);
  const [edgeVersion, setEdgeVersion] = useState<string>("v9.2");
  const [chartCtx, setChartCtx] = useState<ActiveChartContext | null>(() => getActiveChartContext());
  const [symbol, setSymbol] = useState<string>(() => getActiveChartContext()?.symbol || readInitialSymbol());
  const [timeframe, setTimeframe] = useState<string>(() => getActiveChartContext()?.timeframe || "M15");
  const [engineMode, setEngineMode] = useState<"local" | "hub">("local");
  const [prompt, setPrompt] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [latest, setLatest] = useState<RoutedAiResponse | null>(null);
  const [history, setHistory] = useState<Exchange[]>([]);
  const [listening, setListening] = useState(false);
  const [liveTranscript, setLiveTranscript] = useState("");
  const [speakReplies, setSpeakReplies] = useState<boolean>(true);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const autoRoutedKeyRef = useRef<string>("");
  const voiceSessionRef = useRef<VoiceSession | null>(null);
  const holdStartedAtRef = useRef<number>(0);
  const voiceSupported = voiceCaptureSupported();
  const ttsSupported = voiceReplySupported();

  const hidden = route.page === "ai";

  // Follow the Chart page's live symbol, timeframe, and in-memory candles for zero-fetch local inference.
  useEffect(() => {
    return subscribeActiveChartContext((ctx) => {
      setChartCtx(ctx);
      if (ctx) {
        setSymbol(ctx.symbol);
        setTimeframe(ctx.timeframe);
      }
    });
  }, []);

  // Pre-warm on-device WASM models in the background once mounted so first click is fast.
  useEffect(() => {
    let alive = true;
    const timer = window.setTimeout(() => {
      void prewarmTalyonAi().then((report) => {
        if (!alive || !report) return;
        setEdgeReady(report.routerLoaded || report.tradeLmLoaded);
        if (report.manifest?.version) {
          setEdgeVersion(report.manifest.version.replace(/^talyon-ai-/, "").split("-open")[0] || "v9.2");
        }
      });
    }, 600);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, []);

  // Sync active symbol from open positions or URL when navigating outside Chart.
  useEffect(() => {
    if (route.page === "chart" && chartCtx) {
      setSymbol(chartCtx.symbol);
      setTimeframe(chartCtx.timeframe);
      return;
    }
    const q = new URLSearchParams(window.location.search).get("symbol")?.trim().toUpperCase();
    if (q) {
      setSymbol(q);
      return;
    }
    const firstPos = live?.positions?.[0]?.symbol;
    if (firstPos) setSymbol(firstPos.toUpperCase());
  }, [route, live?.positions, chartCtx]);

  // Global Alt+A toggle and Escape close.
  useEffect(() => {
    if (hidden) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.altKey && !e.ctrlKey && !e.metaKey && e.key.toLowerCase() === "a") {
        e.preventDefault();
        setOpen((v) => !v);
      } else if (e.key === "Escape" && open) {
        e.preventDefault();
        setOpen(false);
      }
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [hidden, open]);

  useEffect(() => {
    if (open) {
      window.setTimeout(() => inputRef.current?.focus(), 40);
    }
  }, [open]);

  const runQuery = useCallback(
    async (opts: { prompt?: string; symbol?: string; timeframe?: string; headline?: string; preferLocal?: boolean; spoken?: boolean }) => {
      setBusy(true);
      setError(null);
      const activeSym = (opts.symbol ?? symbol).toUpperCase();
      const activeTf = (opts.timeframe ?? timeframe).toUpperCase();
      const liveBarsForPair =
        chartCtx &&
        chartCtx.symbol === activeSym &&
        chartCtx.timeframe === activeTf &&
        chartCtx.bars.length >= 60
          ? chartCtx.bars
          : undefined;
      try {
        const res = await askTalyonAi({
          hub,
          signedIn: Boolean(user),
          symbol: activeSym,
          timeframe: activeTf,
          ...(liveBarsForPair ? { bars: liveBarsForPair } : {}),
          ...(opts.prompt ? { prompt: opts.prompt } : {}),
          ...(opts.headline ? { headline: opts.headline } : {}),
          preferLocal: opts.preferLocal ?? engineMode === "local",
          account: {
            equity: live?.equity ?? null,
            freeMargin:
              live && Number.isFinite(live.equity) && Number.isFinite(live.margin)
                ? Math.max(0, live.equity - live.margin)
                : null,
            usedMargin: live?.margin ?? null,
            riskPct: 0.5,
          },
        });
        setLatest(res);
        setSymbol(res.symbol);
        if (res.chart_actions && res.chart_actions.length > 0) {
          dispatchAiChartActions(res.symbol, res.chart_actions);
        }
        if (opts.prompt?.trim()) {
          setHistory((prev) => [{ id: Date.now(), prompt: opts.prompt!.trim(), response: res }, ...prev].slice(0, 6));
        }
        if (opts.spoken && speakReplies && ttsSupported) {
          const spokenVerdict = res.action === "WAIT"
            ? res.answer || res.explanation
            : `${res.action} on ${res.symbol} at ${Math.round(res.confidence * 100)} percent. ${res.answer || res.explanation}`;
          speakVoiceReply(spokenVerdict);
        }
      } catch (e) {
        setError(friendlyError(e));
      } finally {
        setBusy(false);
      }
    },
    [hub, user, symbol, timeframe, engineMode, live, chartCtx, speakReplies, ttsSupported],
  );

  const stopVoice = useCallback(() => {
    voiceSessionRef.current?.stop();
    voiceSessionRef.current = null;
  }, []);

  const beginVoice = useCallback(() => {
    if (listening) {
      stopVoice();
      return;
    }
    stopVoiceReply();
    setError(null);
    setLiveTranscript("");
    const session = startVoiceCapture({
      onPartial: (t) => setLiveTranscript(t),
      onFinal: (spokenText) => {
        setListening(false);
        setLiveTranscript("");
        voiceSessionRef.current = null;
        setOpen(true);
        const ctx = getActiveChartContext();
        const targetSym = ctx?.symbol ?? symbol;
        const targetTf = ctx?.timeframe ?? timeframe;
        autoRoutedKeyRef.current = `${targetSym}:${targetTf}`;
        void runQuery({
          prompt: spokenText,
          symbol: targetSym,
          timeframe: targetTf,
          preferLocal: true,
          spoken: true,
        });
      },
      onError: (msg) => {
        setListening(false);
        setLiveTranscript("");
        voiceSessionRef.current = null;
        setOpen(true);
        setError(msg);
      },
      onEnd: () => {
        setListening(false);
        voiceSessionRef.current = null;
      },
    });
    if (session) {
      voiceSessionRef.current = session;
      setListening(true);
      holdStartedAtRef.current = Date.now();
    }
  }, [listening, stopVoice, symbol, timeframe, runQuery]);

  // Press-and-hold walkie-talkie OR quick tap-to-talk: releasing after >320 ms stops & sends right away.
  const handleTalkPointerDown = useCallback(() => {
    if (listening) {
      stopVoice();
      return;
    }
    beginVoice();
  }, [listening, stopVoice, beginVoice]);

  const handleTalkPointerUp = useCallback(() => {
    if (!listening) return;
    if (Date.now() - holdStartedAtRef.current >= 320) {
      stopVoice();
    }
  }, [listening, stopVoice]);

  useEffect(() => () => {
    voiceSessionRef.current?.cancel();
    stopVoiceReply();
  }, []);

  // Allow ChartPage's "Talk to AI" button (or any screen) to start press-and-talk or open the drawer immediately.
  useEffect(() => {
    if (hidden) return;
    return subscribeOpenFloatingAi((req) => {
      if (req.startVoice) {
        if (voiceSupported) {
          beginVoice();
        } else {
          setOpen(true);
          const ctx = getActiveChartContext();
          const targetSym = ctx?.symbol ?? symbol;
          const targetTf = ctx?.timeframe ?? timeframe;
          autoRoutedKeyRef.current = `${targetSym}:${targetTf}`;
          void runQuery({ symbol: targetSym, timeframe: targetTf, preferLocal: true });
        }
        return;
      }
      setOpen(true);
      if (req.autoRoute || req.prompt) {
        const ctx = getActiveChartContext();
        const targetSym = ctx?.symbol ?? symbol;
        const targetTf = ctx?.timeframe ?? timeframe;
        autoRoutedKeyRef.current = `${targetSym}:${targetTf}`;
        void runQuery({
          symbol: targetSym,
          timeframe: targetTf,
          ...(req.prompt ? { prompt: req.prompt } : {}),
          preferLocal: true,
        });
      }
    });
  }, [hidden, symbol, timeframe, runQuery, beginVoice, voiceSupported]);

  // On /chart, opening the floating AI auto-routes the live chart candles immediately (<5 ms local WASM).
  useEffect(() => {
    if (!open || route.page !== "chart" || busy) return;
    const key = `${symbol}:${timeframe}`;
    if (autoRoutedKeyRef.current === key && latest?.symbol === symbol && latest?.timeframe === timeframe) return;
    if (chartCtx && chartCtx.symbol === symbol && chartCtx.timeframe === timeframe && chartCtx.bars.length >= 60) {
      autoRoutedKeyRef.current = key;
      void runQuery({ symbol, timeframe, preferLocal: engineMode === "local" });
    }
  }, [open, route.page, symbol, timeframe, chartCtx, busy, latest, engineMode, runQuery]);

  const onSubmit = (e: FormEvent) => {
    e.preventDefault();
    const q = prompt.trim();
    if (!q || busy) return;
    setPrompt("");
    void runQuery({ prompt: q });
  };

  if (hidden) return null;

  const isChart = route.page === "chart";
  const allSymbols = QUICK_SYMBOLS.includes(symbol) ? QUICK_SYMBOLS : [symbol, ...QUICK_SYMBOLS];

  return (
    <>
      {!open && (
        <div className={`ai-fab-group${isChart ? " is-chart" : ""}`}>
          {listening && (
            <div className="ai-voice-toast" role="status" aria-live="polite">
              <span className="ai-voice-pulse" aria-hidden="true" />
              <span>{liveTranscript || "Listening… speak your question"}</span>
              <button type="button" className="ai-voice-stop" onClick={stopVoice}>
                Done
              </button>
            </div>
          )}
          <div className="ai-fab-row">
            {voiceSupported && (
              <button
                type="button"
                className={`ai-talk-fab${listening ? " is-listening" : ""}`}
                aria-label={listening ? "Stop talking to AI" : `Hold or tap to talk to ${aiLabel}`}
                aria-pressed={listening}
                title="Hold to talk (or tap once to speak hands-free)"
                onPointerDown={handleTalkPointerDown}
                onPointerUp={handleTalkPointerUp}
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    beginVoice();
                  }
                }}
              >
                <span className="ai-talk-mic" aria-hidden="true">🎙</span>
                <span>{listening ? "Listening…" : "Talk"}</span>
              </button>
            )}
            <button
              type="button"
              className="ai-fab"
              aria-label={`Open ${aiLabel} assistant`}
              aria-expanded={false}
              title={`Ask ${aiLabel} in place (Alt+A)`}
              onClick={() => setOpen(true)}
            >
              <span className={`ai-fab-dot${edgeReady ? " is-ready" : ""}`} aria-hidden="true" />
              <span>Ask AI</span>
              <span className="ai-fab-kbd" aria-hidden="true">Alt+A</span>
            </button>
          </div>
        </div>
      )}

      {open && (
        <div
          className="ai-drawer-backdrop"
          onClick={(e) => {
            if (e.target === e.currentTarget) setOpen(false);
          }}
        >
          <aside className="ai-drawer" role="dialog" aria-modal="true" aria-label={`${aiLabel} Router`}>
            <header className="ai-drawer-head">
              <div className="ai-drawer-title-group">
                <h2 className="ai-drawer-title">{aiLabel}</h2>
                <span className={`ai-drawer-pill${edgeReady ? " is-live" : ""}`}>
                  {chartCtx && chartCtx.symbol === symbol && chartCtx.timeframe === timeframe && chartCtx.bars.length >= 60
                    ? `Live chart · ${chartCtx.bars.length} bars`
                    : edgeReady
                      ? `${edgeVersion} · Edge ready`
                      : `${edgeVersion} · Router`}
                </span>
              </div>
              <div className="ai-drawer-head-actions">
                {ttsSupported && (
                  <button
                    type="button"
                    className={`ai-voice-toggle${speakReplies ? " is-on" : ""}`}
                    aria-pressed={speakReplies}
                    title={speakReplies ? "Voice replies on (click to mute)" : "Voice replies muted"}
                    onClick={() => {
                      const next = !speakReplies;
                      setSpeakReplies(next);
                      if (!next) stopVoiceReply();
                    }}
                  >
                    {speakReplies ? "Voice on" : "Muted"}
                  </button>
                )}
                <Link to="/ai" className="ai-drawer-link" onClick={() => setOpen(false)}>
                  Full Desk
                </Link>
                <button
                  type="button"
                  className="ai-drawer-close"
                  aria-label={`Close ${aiLabel}`}
                  onClick={() => setOpen(false)}
                >
                  ×
                </button>
              </div>
            </header>

            <div className="ai-drawer-controls">
              <select
                className="ai-drawer-select"
                aria-label="Market symbol"
                value={symbol}
                onChange={(e) => setSymbol(e.target.value)}
              >
                {allSymbols.map((s) => (
                  <option key={s} value={s}>
                    {s}
                  </option>
                ))}
              </select>
              <div className="ai-tf-group" role="group" aria-label="Timeframe">
                {TIMEFRAMES.map((tf) => (
                  <button
                    key={tf}
                    type="button"
                    className={`ai-tf-btn${timeframe === tf ? " is-active" : ""}`}
                    aria-pressed={timeframe === tf}
                    onClick={() => setTimeframe(tf)}
                  >
                    {tf}
                  </button>
                ))}
              </div>
              <div className="ai-tf-group" role="group" aria-label="AI execution mode">
                <button
                  type="button"
                  className={`ai-tf-btn${engineMode === "local" ? " is-active" : ""}`}
                  aria-pressed={engineMode === "local"}
                  title="Run all AI models 100% locally on your device in WebAssembly"
                  onClick={() => setEngineMode("local")}
                >
                  Local
                </button>
                {user && (
                  <button
                    type="button"
                    className={`ai-tf-btn${engineMode === "hub" ? " is-active" : ""}`}
                    aria-pressed={engineMode === "hub"}
                    title="Route via Hub server with live news calendar hold"
                    onClick={() => setEngineMode("hub")}
                  >
                    Hub
                  </button>
                )}
              </div>
            </div>

            <div className="ai-quick-row" role="group" aria-label="Quick AI actions">
              <button
                type="button"
                className="ai-quick-chip"
                disabled={busy}
                onClick={() => void runQuery({ prompt: `Draw entry, stop loss, and target lines for ${symbol} ${timeframe}` })}
              >
                Draw entry lines
              </button>
              <button
                type="button"
                className="ai-quick-chip"
                disabled={busy}
                onClick={() => void runQuery({ prompt: `Mark support and resistance levels on ${symbol} ${timeframe}` })}
              >
                Support &amp; Res
              </button>
              <button
                type="button"
                className="ai-quick-chip"
                disabled={busy}
                onClick={() => void runQuery({ prompt: `Route ${symbol} ${timeframe} setup` })}
              >
                Route {symbol}
              </button>
              <button
                type="button"
                className="ai-quick-chip"
                disabled={busy}
                onClick={() => void runQuery({ prompt: `Check lot sizing and margin headroom for ${symbol}`, preferLocal: true })}
              >
                Tilt &amp; Margin
              </button>
              <button
                type="button"
                className="ai-quick-chip"
                disabled={busy}
                onClick={() => void runQuery({ prompt: `Clear AI lines on ${symbol}`, preferLocal: true })}
              >
                Clear AI lines
              </button>
            </div>

            <div className="ai-drawer-body">
              {listening && (
                <div className="ai-voice-banner" role="status" aria-live="polite">
                  <span className="ai-voice-pulse" aria-hidden="true" />
                  <span>{liveTranscript || "Listening… release or tap Done when finished"}</span>
                  <button type="button" className="ai-voice-stop" onClick={stopVoice}>
                    Done
                  </button>
                </div>
              )}
              {error && <p className="ai-drawer-error" role="alert">{error}</p>}

              {!latest && !busy && (
                <div className="ai-verdict-card">
                  <p className="ai-answer-text">
                    Tap <strong>Route {symbol}</strong> for an instant Nexus-MoE + Nexus {edgeVersion} verdict with Pre-Trade
                    Margin Shield and all 5 Non-Decision AI guards, or ask any market, headline, or risk question below.
                  </p>
                </div>
              )}

              {busy && (
                <div className="ai-verdict-card" role="status">
                  <p className="ai-answer-text">Routing {symbol} ({timeframe}) through Nexus-MoE &amp; Margin Shield…</p>
                </div>
              )}

              {latest && (
                <section className="ai-verdict-card" aria-label="Routed AI verdict">
                  <div className="ai-verdict-top">
                    <span className={actionClass(latest.action)}>
                      {actionGlyph(latest.action)}{latest.action === "WAIT" ? "" : ` · ${Math.round(latest.confidence * 100)}%`}
                    </span>
                    <span className="ai-meta-line">
                      {latest.source === "on-device-wasm" ? "On-device Local" : "Hub Route"} · {latest.latency_ms} ms
                    </span>
                  </div>

                  <div className="ai-meta-line">
                    {latest.symbol} · {latest.timeframe} ({latest.track}) · Expert: <strong>{latest.primary_expert}</strong> · Exit:{" "}
                    {latest.recommended_exit_mode}
                  </div>

                  <div className={marginClass(latest.margin_guard.status)}>
                    <span>
                      <strong>Margin Shield: {latest.margin_guard.status}</strong> — {latest.margin_guard.note}
                    </span>
                  </div>

                  <div className="ai-guard-grid">
                    <div className="ai-guard-chip">
                      <span className="ai-guard-label">Macro Regime</span>
                      <span className="ai-guard-value">
                        {latest.non_decision.macro_regime
                          ? `${latest.non_decision.macro_regime.regime} (×${latest.non_decision.macro_regime.heat_multiplier.toFixed(2)})`
                          : "—"}
                      </span>
                    </div>
                    <div className="ai-guard-chip">
                      <span className="ai-guard-label">TiltGuard</span>
                      <span className="ai-guard-value">
                        {latest.non_decision.tilt_guard
                          ? `${latest.non_decision.tilt_guard.level} (${Math.round(latest.non_decision.tilt_guard.tilt_prob * 100)}%)`
                          : "—"}
                      </span>
                    </div>
                    <div className="ai-guard-chip">
                      <span className="ai-guard-label">TailRisk 5d</span>
                      <span className="ai-guard-value">
                        {latest.non_decision.tail_risk
                          ? `${Math.round(latest.non_decision.tail_risk.tail_stress_prob * 100)}% stress`
                          : "—"}
                      </span>
                    </div>
                    <div className="ai-guard-chip">
                      <span className="ai-guard-label">ExecCost</span>
                      <span className="ai-guard-value">{latest.non_decision.exec_cost?.style ?? "—"}</span>
                    </div>
                    {latest.non_decision.news_pulse && (
                      <div className="ai-guard-chip">
                        <span className="ai-guard-label">NewsPulse v2</span>
                        <span className="ai-guard-value">
                          {latest.non_decision.news_pulse.sentiment} · shock{" "}
                          {Math.round(latest.non_decision.news_pulse.vol_shock_prob * 100)}%
                        </span>
                      </div>
                    )}
                  </div>

                  {latest.levels && (
                    <div className="ai-levels-row">
                      <span>
                        <em className="ai-guard-label">Entry</em>
                        <strong>{formatNum(latest.levels.entry)}</strong>
                      </span>
                      <span>
                        <em className="ai-guard-label">Stop</em>
                        <strong>{formatNum(latest.levels.stop_loss)}</strong>
                      </span>
                      <span>
                        <em className="ai-guard-label">Target</em>
                        <strong>{formatNum(latest.levels.take_profit)}</strong>
                      </span>
                      <span>
                        <em className="ai-guard-label">R:R</em>
                        <strong>{latest.levels.rr.toFixed(2)}</strong>
                      </span>
                    </div>
                  )}

                  <p className="ai-answer-text">{latest.answer || latest.explanation}</p>
                  {latest.bullets.length > 0 && (
                    <ul className="ai-bullets">
                      {latest.bullets.map((b) => (
                        <li key={b}>{b}</li>
                      ))}
                    </ul>
                  )}
                </section>
              )}

              {history.length > 1 && (
                <div className="stack">
                  {history.slice(1).map((item) => (
                    <div key={item.id} className="ai-history-item">
                      <p className="ai-history-q">{item.prompt}</p>
                      <p className="ai-answer-text">
                        <strong>{actionGlyph(item.response.action)}</strong> ({item.response.symbol} {item.response.timeframe}) —{" "}
                        {item.response.answer}
                      </p>
                    </div>
                  ))}
                </div>
              )}
            </div>

            <form className="ai-drawer-form" onSubmit={onSubmit}>
              {voiceSupported && (
                <button
                  type="button"
                  className={`ai-drawer-mic${listening ? " is-listening" : ""}`}
                  aria-label={listening ? "Stop talking" : "Hold or tap to talk"}
                  aria-pressed={listening}
                  title="Hold to talk, or tap to speak"
                  disabled={busy}
                  onPointerDown={handleTalkPointerDown}
                  onPointerUp={handleTalkPointerUp}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" || e.key === " ") {
                      e.preventDefault();
                      beginVoice();
                    }
                  }}
                >
                  {listening ? "Stop" : "Talk"}
                </button>
              )}
              <input
                ref={inputRef}
                type="text"
                className="ai-drawer-input"
                aria-label={`Ask ${aiLabel}`}
                placeholder={listening ? "Listening…" : "Ask about any market, headline, or risk…"}
                value={prompt}
                onChange={(e) => setPrompt(e.target.value)}
                disabled={busy}
              />
              <button type="submit" className="ai-drawer-send" disabled={busy || !prompt.trim()}>
                Ask
              </button>
            </form>

            <footer className="ai-drawer-foot">{latest?.disclaimer ?? AI_DISCLAIMER}</footer>
          </aside>
        </div>
      )}
    </>
  );
}
