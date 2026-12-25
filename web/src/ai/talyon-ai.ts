// Unified Talyon AI Facade (`askTalyonAi`):
// Routes transparently across On-Device WASM (`Nexus-MoE Router`, `Nexus v9.2/v10`,
// 5 Non-Decision AI guards, `TradeLM`) and the read-only Hub `POST /v1/ai/route` endpoint.
// Keeps UI decoupled from raw feature vectors so v9.2 -> v10 upgrades drop in seamlessly.

import { AiDeskApi, type MarginGuardStatus, type RoutedAiResponse } from "../api/ai";
import type { Hub } from "../api/hub";
import {
  bootEdgeAi,
  chatTradeLmOnDevice,
  decideV9BarsOnDevice,
  edgeAiStatus,
  evaluateExecCostOnDevice,
  evaluateMacroRegimeOnDevice,
  evaluateTailRiskOnDevice,
  evaluateTiltOnDevice,
  routeDecideOnDevice,
  scoreNewsPulseOnDevice,
  type EdgeAiBar,
  type EdgeAiBootReport,
  type EdgeV9Track,
} from "../wasm/edge-ai";

export const AI_DISCLAIMER =
  "AI analysis is educational and probabilistic, not financial advice. Always verify stops, sizing, and broker margin before trading.";

export interface ActiveChartContext {
  symbol: string;
  timeframe: string;
  bars: EdgeAiBar[];
}

export interface OpenFloatingAiRequest {
  autoRoute?: boolean;
  prompt?: string;
  startVoice?: boolean;
}

let currentChartContext: ActiveChartContext | null = null;
const chartContextListeners = new Set<(ctx: ActiveChartContext | null) => void>();
const openFloatingAiListeners = new Set<(req: OpenFloatingAiRequest) => void>();

/** Published by ChartPage so FloatingAiDock can run <5 ms zero-fetch local WASM inference on live candles. */
export function publishActiveChartContext(ctx: ActiveChartContext | null): void {
  currentChartContext = ctx
    ? {
        symbol: ctx.symbol.trim().toUpperCase(),
        timeframe: ctx.timeframe.trim().toUpperCase(),
        bars: ctx.bars,
      }
    : null;
  for (const fn of chartContextListeners) fn(currentChartContext);
}

export function getActiveChartContext(): ActiveChartContext | null {
  return currentChartContext;
}

export function subscribeActiveChartContext(fn: (ctx: ActiveChartContext | null) => void): () => void {
  chartContextListeners.add(fn);
  return () => {
    chartContextListeners.delete(fn);
  };
}

/** Open the always-available FloatingAiDock from any toolbar (e.g., Chart page "Fast AI" button). */
export function requestOpenFloatingAi(req: OpenFloatingAiRequest = {}): void {
  for (const fn of openFloatingAiListeners) fn(req);
}

export function subscribeOpenFloatingAi(fn: (req: OpenFloatingAiRequest) => void): () => void {
  openFloatingAiListeners.add(fn);
  return () => {
    openFloatingAiListeners.delete(fn);
  };
}

export interface AiAccountSnapshot {
  equity?: number | null;
  freeMargin?: number | null;
  usedMargin?: number | null;
  riskPct?: number | null;
  consecutiveLosses?: number | null;
  dailyDdPct?: number | null;
}

export interface AskTalyonAiInput {
  hub: Hub;
  signedIn: boolean;
  prompt?: string;
  symbol?: string;
  timeframe?: string;
  bars?: EdgeAiBar[];
  headline?: string;
  account?: AiAccountSnapshot;
  preferLocal?: boolean;
}

const SYMBOL_ALIASES: [RegExp, string][] = [
  [/\b(xauusd|xau|gold)\b/i, "XAUUSD"],
  [/\b(btcusd|btc|bitcoin)\b/i, "BTCUSD"],
  [/\b(ethusd|eth|ethereum)\b/i, "ETHUSD"],
  [/\b(nas100|nq|nasdaq|us100)\b/i, "NAS100"],
  [/\b(spx500|sp500|spx|us500|spy)\b/i, "SPX500"],
  [/\b(ger40|dax|de40)\b/i, "GER40"],
  [/\b(uk100|ftse)\b/i, "UK100"],
  [/\b(eurusd|euro)\b/i, "EURUSD"],
  [/\b(gbpusd|cable)\b/i, "GBPUSD"],
  [/\b(usdjpy|yen)\b/i, "USDJPY"],
  [/\b(gbpjpy)\b/i, "GBPJPY"],
  [/\b(eurjpy)\b/i, "EURJPY"],
  [/\b(audusd|aussie)\b/i, "AUDUSD"],
  [/\b(usdcad|loonie)\b/i, "USDCAD"],
  [/\b(solusd|sol)\b/i, "SOLUSD"],
  [/\b(ym_f|ym=f|dow|us30)\b/i, "YM_F"],
  [/\b(rty_f|rty=f|russell)\b/i, "RTY_F"],
  [/\b(msft|microsoft)\b/i, "MSFT"],
];

export function detectSymbolInText(text: string, fallback = "XAUUSD"): string {
  const clean = text.trim();
  if (clean) {
    for (const [re, sym] of SYMBOL_ALIASES) {
      if (re.test(clean)) return sym;
    }
  }
  return (fallback || "XAUUSD").toUpperCase();
}

export function normalizeTfAndTrack(timeframe?: string, prompt = ""): { tf: string; track: EdgeV9Track } {
  const raw = (timeframe ?? "").trim().toUpperCase();
  const pick =
    raw ||
    (/\b(d1|daily|w1|weekly)\b/i.test(prompt)
      ? "D1"
      : /\b(h4|4h)\b/i.test(prompt)
        ? "H4"
        : /\b(h1|1h|swing)\b/i.test(prompt)
          ? "H1"
          : /\b(m5|5m|scalp)\b/i.test(prompt)
            ? "M5"
            : "M15");
  if (pick === "D1" || pick === "DAILY") return { tf: "D1", track: "daily" };
  if (pick === "W1" || pick === "WEEKLY") return { tf: "W1", track: "daily" };
  if (pick === "H4" || pick === "4H") return { tf: "H4", track: "intraday" };
  if (pick === "H1" || pick === "1H") return { tf: "H1", track: "intraday" };
  if (pick === "M5" || pick === "5M") return { tf: "M5", track: "intraday" };
  if (pick === "M1" || pick === "1M") return { tf: "M1", track: "intraday" };
  return { tf: "M15", track: "intraday" };
}

export function looksLikeHeadline(text: string): boolean {
  const trimmed = text.trim();
  if (trimmed.length < 24) return false;
  return /\b(fed|cpi|eps|fomc|guidance|tariff|yield|inflation|rate|cfo|earnings|gdp|payroll|nfp|sec)\b/i.test(trimmed);
}

/** Symmetric pre-trade Margin Shield (mirrors hub `compute_margin_guard`). */
export function computeLocalMarginGuard(params: {
  equity?: number | null;
  freeMargin?: number | null;
  usedMargin?: number | null;
  requestedRiskPct?: number | null;
  tiltSizeMult?: number;
  macroHeatMult?: number;
  tailHeatScale?: number;
}): MarginGuardStatus {
  const eq = typeof params.equity === "number" && Number.isFinite(params.equity) && params.equity > 0 ? params.equity : null;
  const fm = typeof params.freeMargin === "number" && Number.isFinite(params.freeMargin) && params.freeMargin >= 0 ? params.freeMargin : null;
  const um = typeof params.usedMargin === "number" && Number.isFinite(params.usedMargin) && params.usedMargin >= 0 ? params.usedMargin : null;
  const reqRisk = typeof params.requestedRiskPct === "number" && Number.isFinite(params.requestedRiskPct) ? params.requestedRiskPct : 0.5;

  const headroom =
    eq !== null && fm !== null
      ? Math.max(0, Math.min(100, (fm / eq) * 100))
      : eq !== null && um !== null
        ? Math.max(0, Math.min(100, (Math.max(0, eq - um) / eq) * 100))
        : null;

  const baseCap = eq !== null && eq < 1000 ? 0.5 : eq !== null && eq < 5000 ? 0.75 : 1.0;
  const mult = Math.max(0.15, Math.min(1.25, (params.tiltSizeMult ?? 1) * (params.macroHeatMult ?? 1) * (params.tailHeatScale ?? 1)));
  const maxSafe = Math.round(baseCap * mult * 100) / 100;

  if (headroom !== null) {
    const hrRounded = Math.round(headroom * 10) / 10;
    if (headroom < 35) {
      return {
        status: "BLOCKED",
        headroom_pct: hrRounded,
        max_safe_risk_pct: 0,
        note: `Free margin headroom is ${hrRounded.toFixed(1)}% (< 35%). Pre-trade Margin Shield blocks new risk to prevent margin calls.`,
      };
    }
    if (headroom < 60 || reqRisk > maxSafe * 1.25) {
      return {
        status: "CAUTION",
        headroom_pct: hrRounded,
        max_safe_risk_pct: maxSafe,
        note: `Margin headroom ${hrRounded.toFixed(1)}%. Cap risk at ${maxSafe.toFixed(2)}% per trade under current regime.`,
      };
    }
    return {
      status: "PASS",
      headroom_pct: hrRounded,
      max_safe_risk_pct: maxSafe,
      note: `Margin headroom ${hrRounded.toFixed(1)}% healthy. Safe per-trade risk cap: ${maxSafe.toFixed(2)}%.`,
    };
  }

  if (reqRisk > maxSafe * 1.5) {
    return {
      status: "CAUTION",
      headroom_pct: null,
      max_safe_risk_pct: maxSafe,
      note: `Requested ${reqRisk.toFixed(2)}% exceeds regime-adjusted safe cap (${maxSafe.toFixed(2)}%).`,
    };
  }
  return {
    status: "PASS",
    headroom_pct: null,
    max_safe_risk_pct: maxSafe,
    note: `Pre-trade Margin Shield active. Safe risk cap: ${maxSafe.toFixed(2)}%.`,
  };
}

let prewarmTask: Promise<EdgeAiBootReport | null> | null = null;
let cachedVersion = "talyon-ai-v9.2";

const BAR_CACHE_TTL_MS = 15_000;
const barCache = new Map<string, { at: number; bars: EdgeAiBar[] }>();

/** Hydrate closed OHLCV bars for local on-device WASM inference (short 15s memory cache). */
async function fetchBarsForLocalAi(hub: Hub, signedIn: boolean, symbol: string, tf: string): Promise<EdgeAiBar[]> {
  const key = `${symbol}:${tf}`;
  const hit = barCache.get(key);
  if (hit && Date.now() - hit.at < BAR_CACHE_TTL_MS && hit.bars.length >= 60) {
    return hit.bars;
  }
  const mapBars = (rows: Array<{ time: number; open: number; high: number; low: number; close: number; volume?: number }>): EdgeAiBar[] =>
    rows.map((b) => ({
      time: b.time,
      open: b.open,
      high: b.high,
      low: b.low,
      close: b.close,
      volume: typeof b.volume === "number" && Number.isFinite(b.volume) ? b.volume : 0,
    }));

  const tryList = signedIn
    ? [() => hub.bars(symbol, tf, 240), () => hub.publicBars(symbol, tf, 240)]
    : [() => hub.publicBars(symbol, tf, 240)];
  for (const load of tryList) {
    try {
      const raw = await load();
      if (Array.isArray(raw) && raw.length >= 60) {
        const bars = mapBars(raw);
        barCache.set(key, { at: Date.now(), bars });
        return bars;
      }
    } catch {
      // Try next bar source or proceed without bars (TradeLM + 5 Non-Decision guards still run locally).
    }
  }
  return [];
}

/** Pre-warm WASM Edge AI models in the background so opening the floating AI is instant. */
export function prewarmTalyonAi(): Promise<EdgeAiBootReport | null> {
  if (!prewarmTask) {
    prewarmTask = bootEdgeAi()
      .then((report) => {
        if (report?.manifest?.version) cachedVersion = report.manifest.version;
        return report;
      })
      .catch(() => {
        prewarmTask = null;
        return null;
      });
  }
  return prewarmTask;
}

export async function runOnDeviceRoute(input: {
  symbol: string;
  tf: string;
  track: EdgeV9Track;
  prompt: string;
  headline?: string;
  bars?: EdgeAiBar[];
  account?: AiAccountSnapshot;
}): Promise<RoutedAiResponse> {
  const t0 = typeof performance !== "undefined" ? performance.now() : Date.now();
  await prewarmTalyonAi();
  const st = await edgeAiStatus().catch(() => null);
  const hourUtc = new Date().getUTCHours() + new Date().getUTCMinutes() / 60;
  const headline = input.headline?.trim() || (looksLikeHeadline(input.prompt) ? input.prompt.trim() : undefined);

  const [macro, tilt, tail, exec, news] = await Promise.all([
    evaluateMacroRegimeOnDevice({
      vix_level: 17,
      vix_z60: 0,
      vix_chg5: 0,
      yield_curve_10y2y: 0.25,
      dgs10_chg20: 0,
      dgs2_chg20: 0,
      fed_minus_10y: 0.1,
      unemp_chg60: 0,
    }).catch(() => null),
    evaluateTiltOnDevice({
      loss_streak: Math.max(0, input.account?.consecutiveLosses ?? 0),
      mins_since_last_loss: (input.account?.consecutiveLosses ?? 0) > 0 ? 15 : 180,
      lot_escalation_ratio: 1,
      sl_widened_count: 0,
      trades_last_2h: 1,
      daily_dd_pct: Math.max(0, input.account?.dailyDdPct ?? 0),
      off_session: hourUtc >= 21.5 && hourUtc <= 22.5,
      recent_wr_10: 0.5,
    }).catch(() => null),
    evaluateTailRiskOnDevice({
      rv5: 0.14,
      rv20: 0.15,
      rv60: 0.15,
      corr_spy_qqq: 0.85,
      corr_spy_gld: 0.05,
      vix_level: 17,
      vix_chg5: 0,
      yield_curve_10y2y: 0.25,
      dd20_pct: Math.max(0, input.account?.dailyDdPct ?? 0),
    }).catch(() => null),
    evaluateExecCostOnDevice({
      hour_utc: hourUtc,
      spread_to_atr: 0.08,
      bar_range_z: 0,
      vol_z: 0,
      tick_rate_z: 0,
      spread_z: 0,
      h1_range_z: 0,
    }).catch(() => null),
    headline ? scoreNewsPulseOnDevice(headline).catch(() => null) : Promise.resolve(null),
  ]);

  const marginGuard = computeLocalMarginGuard({
    equity: input.account?.equity ?? null,
    freeMargin: input.account?.freeMargin ?? null,
    usedMargin: input.account?.usedMargin ?? null,
    requestedRiskPct: input.account?.riskPct ?? 0.5,
    tiltSizeMult: tilt?.size_cap_mult ?? 1,
    macroHeatMult: macro?.heat_multiplier ?? 1,
    tailHeatScale: tail?.portfolio_heat_scale ?? 1,
  });

  let action: "BUY" | "SELL" | "WAIT" = "WAIT";
  let probs: [number, number, number] = [0.25, 0.25, 0.5];
  let confidence = 0.5;
  let primaryExpert = st?.router?.loaded ? "nexus_router_on_device" : "trade_lm_edge";
  let regimeLabel = macro?.regime ?? "balanced";
  let exitMode = "hybrid_structure";
  let riskMult = macro?.heat_multiplier ?? 1.0;
  let abstainWeight = 0.0;
  let localAtr = 0.0;
  const specialists: RoutedAiResponse["specialists"] = [];

  if (input.bars && input.bars.length >= 60) {
    const [v9, routedRaw] = await Promise.all([
      decideV9BarsOnDevice({ symbol: input.symbol, bars: input.bars, track: input.track }).catch(() => null),
      routeDecideOnDevice({
        symbol: input.symbol,
        bars: input.bars,
        context: { equity: input.account?.equity ?? 10_000, lot_step: 0.01 },
      }).catch(() => null),
    ]);
    const routed = routedRaw as {
      action?: string;
      probs?: [number, number, number];
      confidence?: number;
      abstain_weight?: number;
      primary_expert?: string;
      regime_label?: string;
      recommended_exit_mode?: string;
      risk_multiplier?: number;
      specialists?: RoutedAiResponse["specialists"];
    } | null;

    if (routed?.specialists) specialists.push(...routed.specialists);
    if (routed?.regime_label) regimeLabel = routed.regime_label;
    if (routed?.recommended_exit_mode) exitMode = routed.recommended_exit_mode;
    if (typeof routed?.risk_multiplier === "number") riskMult = routed.risk_multiplier;
    if (typeof routed?.abstain_weight === "number") abstainWeight = routed.abstain_weight;
    if (v9 && Number.isFinite(v9.atr14) && v9.atr14 > 0) localAtr = v9.atr14;

    if (routed?.primary_expert === "abstain_cash" && (routed.abstain_weight ?? 0) >= 0.55) {
      action = "WAIT";
      probs = routed.probs ?? probs;
      confidence = routed.confidence ?? 0.6;
      primaryExpert = "abstain_cash";
    } else if (v9) {
      action = v9.action;
      probs = v9.probs;
      confidence = v9.confidence;
      primaryExpert = v9.model_name;
    } else if (routed?.action) {
      action = (routed.action === "BUY" || routed.action === "SELL" ? routed.action : "WAIT");
      probs = routed.probs ?? probs;
      confidence = routed.confidence ?? 0.5;
      primaryExpert = routed.primary_expert ?? primaryExpert;
    }
  }

  if (marginGuard.status === "BLOCKED" || tilt?.level?.toLowerCase() === "block") {
    action = "WAIT";
  }

  const lastBar = input.bars && input.bars.length > 0 ? input.bars[input.bars.length - 1] : null;
  const levels =
    lastBar && localAtr > 0 && (action === "BUY" || action === "SELL")
      ? {
          entry: lastBar.close,
          stop_loss: action === "BUY" ? lastBar.close - localAtr * 1.2 : lastBar.close + localAtr * 1.2,
          take_profit: action === "BUY" ? lastBar.close + localAtr * 2.1 : lastBar.close - localAtr * 2.1,
          rr: 1.75,
        }
      : null;

  const lmCtx = `symbol ${input.symbol.toLowerCase()} tf ${input.tf.toLowerCase()} track ${input.track} action ${action.toLowerCase()} conf ${Math.round(confidence * 100)}% expert ${primaryExpert.toLowerCase()} regime ${regimeLabel.toLowerCase()} margin ${marginGuard.status.toLowerCase()} tilt ${(tilt?.level ?? "low").toLowerCase()} exec ${(exec?.style ?? "normal").toLowerCase()}`;
  const lmPrompt = input.prompt.trim() || `summarize ${input.symbol} ${input.tf} setup and risk`;
  const lmReply = await chatTradeLmOnDevice(lmPrompt, lmCtx, 48).catch(() => null);

  const bullets: string[] = [
    `On-device verdict: ${action} on ${input.symbol} (${input.tf} · ${input.track}) at ${Math.round(confidence * 100)}% confidence via ${primaryExpert}.`,
    `Margin Shield: ${marginGuard.status} — ${marginGuard.note}`,
  ];
  if (macro || tilt || exec || tail) {
    bullets.push(
      `Guards: Macro ${macro?.regime ?? "—"} (×${(macro?.heat_multiplier ?? 1).toFixed(2)}) · Tilt ${tilt?.level ?? "—"} · Exec ${exec?.style ?? "—"} · Tail ${Math.round((tail?.tail_stress_prob ?? 0) * 100)}%`,
    );
  }
  if (news) {
    bullets.push(`NewsPulse: ${news.sentiment} (vol shock ${Math.round(news.vol_shock_prob * 100)}%, half-life ${news.half_life_hours.toFixed(1)}h)`);
  }

  const explanation =
    lmReply?.reply?.trim() ||
    `${action} on ${input.symbol} (${input.tf}) via ${primaryExpert}. ${marginGuard.note}`;

  const t1 = typeof performance !== "undefined" ? performance.now() : Date.now();
  return {
    source: "on-device-wasm",
    latency_ms: Math.max(1, Math.round(t1 - t0)),
    model_version: cachedVersion,
    symbol: input.symbol,
    timeframe: input.tf,
    track: input.track,
    bars_used: input.bars?.length ?? 0,
    action,
    confidence,
    probs,
    primary_expert: primaryExpert,
    regime_label: regimeLabel,
    recommended_exit_mode: exitMode,
    risk_multiplier: riskMult,
    abstain_weight: abstainWeight,
    news_held: false,
    news_note: null,
    margin_guard: marginGuard,
    non_decision: {
      macro_regime: macro,
      tilt_guard: tilt,
      tail_risk: tail,
      exec_cost: exec,
      news_pulse: news,
    },
    specialists,
    explanation,
    answer: explanation,
    bullets,
    levels,
    disclaimer: AI_DISCLAIMER,
  };
}

/**
 * Single unified entry point for the floating AI drawer and quick actions:
 * - **Local On-Device WASM by default (`preferLocal !== false`):** hydrates OHLCV bars locally
 *   (from chart or `/v1/market/bars` with 15s cache) and runs ALL AI models 100% locally on the
 *   user's device (`Nexus-MoE Router`, `Nexus v9.2/v10`, 5 Non-Decision AI guards, Margin Shield,
 *   and `TradeLM` INT8 BPE) with zero server AI compute.
 * - **Optional Hub `POST /v1/ai/route`:** used when `preferLocal === false` (server news-hold /
 *   hub route mode) or as an automatic fallback if WASM cannot run.
 */
export async function askTalyonAi(input: AskTalyonAiInput): Promise<RoutedAiResponse> {
  const prompt = (input.prompt ?? "").trim();
  const symbol = detectSymbolInText(prompt, input.symbol || "XAUUSD");
  const { tf, track } = normalizeTfAndTrack(input.timeframe, prompt);
  const headline = input.headline?.trim() || (looksLikeHeadline(prompt) ? prompt : undefined);
  const useLocal = input.preferLocal !== false || !input.signedIn || Boolean(input.headline);

  if (useLocal) {
    try {
      const liveChartBars =
        currentChartContext &&
        currentChartContext.symbol === symbol &&
        currentChartContext.timeframe === tf &&
        currentChartContext.bars.length >= 60
          ? currentChartContext.bars
          : null;
      const bars =
        input.bars && input.bars.length >= 60
          ? input.bars
          : liveChartBars ?? (await fetchBarsForLocalAi(input.hub, input.signedIn, symbol, tf));
      return await runOnDeviceRoute({
        symbol,
        tf,
        track,
        prompt,
        ...(headline ? { headline } : {}),
        ...(bars.length ? { bars } : {}),
        ...(input.account ? { account: input.account } : {}),
      });
    } catch {
      if (!input.signedIn) throw new Error("Local Edge AI could not run in this browser context.");
      // Fall through to read-only hub route if WASM fails while signed in.
    }
  }

  const aiApi = new AiDeskApi(input.hub);
  try {
    return await aiApi.route({
      symbol,
      timeframe: tf,
      ...(prompt ? { prompt } : {}),
      ...(headline ? { headline } : {}),
      ...(typeof input.account?.equity === "number" ? { account_equity: input.account.equity } : {}),
      ...(typeof input.account?.freeMargin === "number" ? { free_margin: input.account.freeMargin } : {}),
      ...(typeof input.account?.usedMargin === "number" ? { used_margin: input.account.usedMargin } : {}),
      ...(typeof input.account?.riskPct === "number" ? { risk_pct: input.account.riskPct } : {}),
    });
  } catch {
    return runOnDeviceRoute({
      symbol,
      tf,
      track,
      prompt,
      ...(headline ? { headline } : {}),
      ...(input.account ? { account: input.account } : {}),
    });
  }
}
