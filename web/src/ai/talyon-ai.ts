// Unified Talyon AI Facade (`askTalyonAi`):
// Routes transparently across On-Device WASM (`Nexus-MoE Router`, `Nexus v9.2/v10`,
// 5 Non-Decision AI guards, `TradeLM`) and the read-only Hub `POST /v1/ai/route` endpoint.
// Keeps UI decoupled from raw feature vectors so v9.2 -> v10 upgrades drop in seamlessly.

import {
  AiDeskApi,
  type AiChartAction,
  type AiPromptIntent,
  type MarginGuardStatus,
  type RoutedAiResponse,
} from "../api/ai";
import type { Hub } from "../api/hub";
import {
  bootEdgeAi,
  decideV9BarsOnDevice,
  edgeAiStatus,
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
const chartActionListeners = new Set<(payload: { symbol: string; actions: AiChartAction[] }) => void>();

/** Dispatch structured AI chart actions (`draw_hline`, `draw_zone`, `draw_trade_plan`, `clear_ai_drawings`) to the open chart. */
export function dispatchAiChartActions(symbol: string, actions: AiChartAction[]): void {
  if (!actions.length) return;
  const norm = symbol.trim().toUpperCase();
  for (const fn of chartActionListeners) fn({ symbol: norm, actions });
}

export function subscribeAiChartActions(
  fn: (payload: { symbol: string; actions: AiChartAction[] }) => void,
): () => void {
  chartActionListeners.add(fn);
  return () => {
    chartActionListeners.delete(fn);
  };
}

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
  if (pick === "M30" || pick === "30M") return { tf: "M30", track: "intraday" };
  if (pick === "M5" || pick === "5M") return { tf: "M5", track: "intraday" };
  if (pick === "M1" || pick === "1M") return { tf: "M1", track: "intraday" };
  return { tf: "M15", track: "intraday" };
}

const TF_SECONDS: Record<string, number> = {
  M1: 60, M5: 300, M15: 900, M30: 1_800, H1: 3_600, H4: 14_400, D1: 86_400, W1: 604_800,
};

/** The finished candles. Feeds end with the one still being drawn; the models learned from finished ones. */
export function closedBars(bars: EdgeAiBar[], tf: string, nowMs = Date.now()): EdgeAiBar[] {
  const last = bars[bars.length - 1];
  return last && last.time + (TF_SECONDS[tf] ?? 900) > nowMs / 1000 ? bars.slice(0, -1) : bars;
}

/** Why no trade can be called on these candles now, if it cannot (the hub's `no_price_now`). */
export function oldPrices(bars: EdgeAiBar[], tf: string, nowMs = Date.now()): string | null {
  const last = bars[bars.length - 1];
  if (!last) return null;
  const secs = TF_SECONDS[tf] ?? 900;
  const grace = Math.min(21_600, Math.max(1_800, 2 * secs));
  return nowMs / 1000 - last.time > secs + grace
    ? "The newest candle is old, so the market is closed or its prices have stopped."
    : null;
}

export function looksLikeHeadline(text: string): boolean {
  const trimmed = text.trim();
  if (trimmed.length < 24) return false;
  return /\b(fed|cpi|eps|fomc|guidance|tariffs?|yields?|inflation|rates?|cfo|earnings|gdp|payrolls?|nfp|sec)\b/i.test(trimmed);
}

/** Classify user prompt into one of 5 actionable trading intents so every question gets a tailored answer. */
export function classifyAiIntent(prompt: string): AiPromptIntent {
  const p = prompt.trim().toLowerCase();
  if (!p) return "why_signal";
  if (/\b(clear|remove|delete|erase|hide|wipe)\b/.test(p) && /\b(line|lines|drawing|drawings|level|levels|zone|zones|ai|clear\s+(?:the\s+|my\s+)?chart)\b/.test(p)) {
    return "clear_drawings";
  }
  if (/\b(supports?|resistances?|s&r|s\/r|supply|demand|fvgs?|key\s+zones?|key\s+levels?|swing\s+highs?|swing\s+lows?)\b/.test(p)) {
    return "support_resistance";
  }
  if (/\b(draw|mark|plot|put\s+a\s+line|add\s+a\s+line)\b/.test(p)) return "draw_entry";
  if (/\b(lot|lots|size|sizing|position\s+size|how\s+much|margin|leverage|risk\s+per\s+trade|tilt)\b/.test(p)) {
    return "sizing_risk";
  }
  if (/\b(draw|mark|plot|put\s+a\s+line|add\s+a\s+line|where\b.*\b(enter|go\s+in|entry|buy|sell|trade|get\s+in)|go\s+into|go\s+in|get\s+in|entry|entries|triggers?|stop[\s-]?loss|take[\s-]?profit|\bsl\b|\btp\b|trade\s+plan|levels?)\b/.test(p)) {
    return "draw_entry";
  }
  return "why_signal";
}

export interface CausalChartLevels {
  lastClose: number;
  atr14: number;
  ema20: number;
  swingHigh20: number;
  swingLow20: number;
  swingHigh60: number;
  swingLow60: number;
  longEntry: number;
  longSl: number;
  longTp1: number;
  longTp2: number;
  shortEntry: number;
  shortSl: number;
  shortTp1: number;
  shortTp2: number;
}

export function fmtPrice(v: number): string {
  if (!Number.isFinite(v) || v <= 0) return "—";
  if (v >= 1000) return v.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  if (v >= 20) return v.toFixed(3);
  if (v >= 0.01) return v.toFixed(5);
  // A coin at 0.00001234 keeps four figures, or its entry and stop read the same.
  return v.toFixed(Math.min(15, Math.max(5, 3 - Math.floor(Math.log10(v)))));
}

/** Strictly causal structural levels computed from the live chart candles (no future leakage). */
export function computeCausalChartLevels(bars: EdgeAiBar[], fallbackAtr = 0): CausalChartLevels | null {
  if (!bars || bars.length < 15) return null;
  const n = bars.length;
  const lastClose = bars[n - 1]!.close;
  if (!Number.isFinite(lastClose) || lastClose <= 0) return null;

  let trSum = 0;
  let trCount = 0;
  for (let i = Math.max(1, n - 14); i < n; i += 1) {
    const cur = bars[i]!;
    const prev = bars[i - 1]!;
    const tr = Math.max(cur.high - cur.low, Math.abs(cur.high - prev.close), Math.abs(cur.low - prev.close));
    if (Number.isFinite(tr) && tr > 0) {
      trSum += tr;
      trCount += 1;
    }
  }
  const atr14 =
    (trCount > 0 ? trSum / trCount : 0) ||
    (Number.isFinite(fallbackAtr) && fallbackAtr > 0 ? fallbackAtr : lastClose * 0.0025);

  const alpha = 2 / 21;
  let ema20 = bars[Math.max(0, n - 60)]!.close;
  for (let i = Math.max(1, n - 60); i < n; i += 1) {
    ema20 = alpha * bars[i]!.close + (1 - alpha) * ema20;
  }

  let swingHigh20 = -Infinity;
  let swingLow20 = Infinity;
  for (let i = Math.max(0, n - 20); i < n; i += 1) {
    if (bars[i]!.high > swingHigh20) swingHigh20 = bars[i]!.high;
    if (bars[i]!.low < swingLow20) swingLow20 = bars[i]!.low;
  }
  let swingHigh60 = swingHigh20;
  let swingLow60 = swingLow20;
  for (let i = Math.max(0, n - 60); i < n; i += 1) {
    if (bars[i]!.high > swingHigh60) swingHigh60 = bars[i]!.high;
    if (bars[i]!.low < swingLow60) swingLow60 = bars[i]!.low;
  }

  const stopDist = atr14 * 1.25;
  const longEntry = Math.max(swingHigh20, lastClose + atr14 * 0.35);
  const shortEntry = Math.min(swingLow20, lastClose - atr14 * 0.35);

  return {
    lastClose,
    atr14,
    ema20,
    swingHigh20,
    swingLow20,
    swingHigh60,
    swingLow60,
    longEntry,
    longSl: longEntry - stopDist,
    longTp1: longEntry + stopDist * 1.8,
    longTp2: longEntry + stopDist * 2.5,
    shortEntry,
    shortSl: shortEntry + stopDist,
    shortTp1: shortEntry - stopDist * 1.8,
    shortTp2: shortEntry - stopDist * 2.5,
  };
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

  if ((params.tiltSizeMult ?? 1) <= 0) {
    return {
      status: "BLOCKED",
      headroom_pct: headroom === null ? null : Math.round(headroom * 10) / 10,
      max_safe_risk_pct: 0,
      note: "Recent losses look like revenge trading. Take a break before any new trade.",
    };
  }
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
        note: `Margin headroom ${hrRounded.toFixed(1)}%. Cap risk at ${maxSafe.toFixed(2)}% per trade.`,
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
      note: `Requested ${reqRisk.toFixed(2)}% exceeds the safe cap (${maxSafe.toFixed(2)}%).`,
    };
  }
  return {
    status: "PASS",
    headroom_pct: null,
    max_safe_risk_pct: maxSafe,
    note: `Pre-trade Margin Shield active. Safe risk cap: ${maxSafe.toFixed(2)}%.`,
  };
}

/** Said with every risk figure: neither the person's own cap nor their broker's smallest trade is known here. */
const SIZE_NOTE = " If your own limit is lower, use that. If your broker's smallest lot would risk more, skip the trade.";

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

  // No live VIX, yields or spread reach the browser: these are ordinary values that keep the risk
  // cap steady. They describe no real day, so they are never shown as a reading.
  const [macro, tilt, tail, news] = await Promise.all([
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
      dd20_pct: 0, // The S&P 500's fall from its 20-day high, not the person's own loss.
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
  let confidence = 0;
  let primaryExpert = st?.router?.loaded ? "nexus_router_on_device" : "trade_lm_edge";
  let regimeLabel = "balanced";
  let exitMode = "hybrid_structure";
  let riskMult = macro?.heat_multiplier ?? 1.0;
  let abstainWeight = 0.0;
  let localAtr = 0.0;
  const specialists: RoutedAiResponse["specialists"] = [];

  const closed = closedBars(input.bars ?? [], input.tf);
  if (closed.length >= 60) {
    const [v9, routedRaw] = await Promise.all([
      decideV9BarsOnDevice({ symbol: input.symbol, bars: closed, track: input.track }).catch(() => null),
      routeDecideOnDevice({
        symbol: input.symbol,
        bars: closed,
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

    // The daily model speaks for a market whose own model is tested, on other candles.
    const own = (routed?.specialists ?? []).filter((s) => s.expert_name !== "abstain_cash" && s.evidence_pass);
    const dailyView = Boolean(v9) && own.length > 0 && !own.some((s) => s.available);
    if (routed?.primary_expert === "abstain_cash" && (routed.abstain_weight ?? 0) >= 0.55 && !dailyView) {
      action = "WAIT";
      probs = routed.probs ?? probs;
      confidence = routed.confidence ?? 0;
      primaryExpert = "abstain_cash";
    } else if (v9) {
      action = v9.action;
      probs = v9.probs;
      confidence = v9.confidence;
      primaryExpert = v9.model_name;
    } else if (routed?.action) {
      action = (routed.action === "BUY" || routed.action === "SELL" ? routed.action : "WAIT");
      probs = routed.probs ?? probs;
      confidence = routed.confidence ?? 0;
      primaryExpert = routed.primary_expert ?? primaryExpert;
    }
  }

  const held = oldPrices(input.bars ?? [], input.tf) ?? (marginGuard.status === "BLOCKED" ? marginGuard.note : null);
  const noView =
    closed.length < 60
      ? `I have only ${closed.length} finished candles and need 60 to judge it.`
      : primaryExpert === "abstain_cash"
        ? (specialists ?? []).some((s) => s.available && s.expert_name !== "abstain_cash")
          ? "conditions are too poor for the tested models to call a direction."
          : "no tested model covers this market or timeframe, so I can't call a direction."
        : confidence <= 0
          ? "the models could not run, so I can't call a direction."
          : null;
  if (held || noView) action = "WAIT";

  const lastBar = input.bars && input.bars.length > 0 ? input.bars[input.bars.length - 1] : null;
  const causal = input.bars ? computeCausalChartLevels(input.bars, localAtr) : null;
  const atr = causal?.atr14 ?? localAtr;
  const levels =
    lastBar && atr > 0 && (action === "BUY" || action === "SELL")
      ? {
          entry: lastBar.close,
          stop_loss: action === "BUY" ? lastBar.close - atr * 1.25 : lastBar.close + atr * 1.25,
          take_profit: action === "BUY" ? lastBar.close + atr * 1.25 * 1.8 : lastBar.close - atr * 1.25 * 1.8,
          rr: 1.8,
        }
      : null;

  const intent = classifyAiIntent(input.prompt);
  const chartActions: AiChartAction[] = [];

  if (intent === "clear_drawings") {
    chartActions.push({ type: "clear_ai_drawings" });
  } else if (intent === "draw_entry" && causal && !held) {
    chartActions.push({ type: "clear_ai_drawings" });
    if (action === "BUY" || action === "SELL") {
      const stopDist = causal.atr14 * 1.25;
      const entry = causal.lastClose;
      const sl = action === "BUY" ? entry - stopDist : entry + stopDist;
      const tp1 = action === "BUY" ? entry + stopDist * 1.8 : entry - stopDist * 1.8;
      const tp2 = action === "BUY" ? entry + stopDist * 2.5 : entry - stopDist * 2.5;
      chartActions.push(
        { type: "draw_trade_plan", side: action, entry, sl, tp1, tp2, label: `AI ${action} Plan` },
        { type: "draw_hline", id: "ai-entry", price: entry, label: `AI ${action} Entry ${fmtPrice(entry)}`, color: "#D9A441", style: "solid" },
        { type: "draw_hline", id: "ai-sl", price: sl, label: `AI SL ${fmtPrice(sl)}`, color: "#EC635E", style: "dashed" },
        { type: "draw_hline", id: "ai-tp1", price: tp1, label: `AI TP1 (1.8R) ${fmtPrice(tp1)}`, color: "#3FBF7F", style: "dashed" },
        { type: "draw_hline", id: "ai-tp2", price: tp2, label: `AI TP2 (2.5R) ${fmtPrice(tp2)}`, color: "#3FBF7F", style: "dashed" },
      );
    } else {
      chartActions.push(
        {
          type: "draw_trade_plan",
          side: "WAIT_TRIGGERS",
          entry: causal.longEntry,
          sl: causal.longSl,
          tp1: causal.longTp1,
          tp2: causal.longTp2,
          alt_entry: causal.shortEntry,
          alt_sl: causal.shortSl,
          alt_tp1: causal.shortTp1,
          label: "AI Conditional Breakout Triggers",
        },
        { type: "draw_hline", id: "ai-long-trigger", price: causal.longEntry, label: `AI Long > ${fmtPrice(causal.longEntry)} (TP ${fmtPrice(causal.longTp1)})`, color: "#3FBF7F", style: "dashed" },
        { type: "draw_hline", id: "ai-long-sl", price: causal.longSl, label: `AI Long SL ${fmtPrice(causal.longSl)}`, color: "#D9A441", style: "dashed" },
        { type: "draw_hline", id: "ai-short-trigger", price: causal.shortEntry, label: `AI Short < ${fmtPrice(causal.shortEntry)} (TP ${fmtPrice(causal.shortTp1)})`, color: "#EC635E", style: "dashed" },
        { type: "draw_hline", id: "ai-short-sl", price: causal.shortSl, label: `AI Short SL ${fmtPrice(causal.shortSl)}`, color: "#D9A441", style: "dashed" },
      );
    }
  } else if (intent === "support_resistance" && causal) {
    const res2 = Math.max(causal.swingHigh60, causal.swingHigh20 + causal.atr14 * 0.5);
    const sup2 = Math.min(causal.swingLow60, causal.swingLow20 - causal.atr14 * 0.5);
    chartActions.push(
      { type: "clear_ai_drawings" },
      { type: "draw_hline", id: "ai-res-2", price: res2, label: `AI Res 2 ${fmtPrice(res2)}`, color: "#EC635E", style: "dashed" },
      { type: "draw_hline", id: "ai-res-1", price: causal.swingHigh20, label: `AI Res 1 ${fmtPrice(causal.swingHigh20)}`, color: "#EC635E", style: "solid" },
      { type: "draw_hline", id: "ai-ema20", price: causal.ema20, label: `AI EMA20 ${fmtPrice(causal.ema20)}`, color: "#D9A441", style: "dashed" },
      { type: "draw_hline", id: "ai-sup-1", price: causal.swingLow20, label: `AI Sup 1 ${fmtPrice(causal.swingLow20)}`, color: "#3FBF7F", style: "solid" },
      { type: "draw_hline", id: "ai-sup-2", price: sup2, label: `AI Sup 2 ${fmtPrice(sup2)}`, color: "#3FBF7F", style: "dashed" },
    );
  }

  const buyPct = Math.round((probs[0] ?? 0.25) * 100);
  const sellPct = Math.round((probs[1] ?? 0.25) * 100);
  const flatPct = Math.round((probs[2] ?? 0.5) * 100);
  const confPct = Math.round(confidence * 100);
  const waitWhy = noView ? `: ${noView.replace(/\.$/, "")}` : ` (Buy ${buyPct}% / Sell ${sellPct}% / Flat ${flatPct}%)`;
  const trendDir = causal ? (causal.lastClose >= causal.ema20 ? "above" : "below") : "near";

  let groundedAnswer: string;
  if (intent === "clear_drawings") {
    groundedAnswer = `Cleared all AI lines from your ${input.symbol} ${input.tf} chart.`;
  } else if (held && (intent === "draw_entry" || intent === "why_signal")) {
    groundedAnswer = `WAIT on ${input.symbol} ${input.tf}. ${held}${intent === "draw_entry" ? " I have not drawn an entry." : ""}`;
  } else if (intent === "draw_entry" && causal) {
    if (action === "BUY" || action === "SELL") {
      const stopDist = causal.atr14 * 1.25;
      const sl = action === "BUY" ? causal.lastClose - stopDist : causal.lastClose + stopDist;
      const tp1 = action === "BUY" ? causal.lastClose + stopDist * 1.8 : causal.lastClose - stopDist * 1.8;
      const tp2 = action === "BUY" ? causal.lastClose + stopDist * 2.5 : causal.lastClose - stopDist * 2.5;
      groundedAnswer = `Drawn ${action} plan on ${input.symbol} ${input.tf}: Entry ${fmtPrice(causal.lastClose)}, SL ${fmtPrice(sl)} (1.25×ATR), TP1 ${fmtPrice(tp1)} (1.8R), TP2 ${fmtPrice(tp2)} (2.5R). Signal confidence is ${confPct}% via ${primaryExpert} with ${marginGuard.status} Margin Shield.`;
    } else {
      groundedAnswer = `Drawn conditional triggers on ${input.symbol} ${input.tf}. Current signal is WAIT${waitWhy}. Watch Long breakout above ${fmtPrice(causal.longEntry)} (SL ${fmtPrice(causal.longSl)} · TP ${fmtPrice(causal.longTp1)}) or Short breakdown below ${fmtPrice(causal.shortEntry)} (SL ${fmtPrice(causal.shortSl)} · TP ${fmtPrice(causal.shortTp1)}).`;
    }
  } else if (intent === "support_resistance" && causal) {
    const res2 = Math.max(causal.swingHigh60, causal.swingHigh20 + causal.atr14 * 0.5);
    const sup2 = Math.min(causal.swingLow60, causal.swingLow20 - causal.atr14 * 0.5);
    groundedAnswer = `Marked key ${input.symbol} ${input.tf} structure on your chart: Resistance at ${fmtPrice(causal.swingHigh20)} & ${fmtPrice(res2)}, Support at ${fmtPrice(causal.swingLow20)} & ${fmtPrice(sup2)}. Price (${fmtPrice(causal.lastClose)}) is trading ${trendDir} EMA20 (${fmtPrice(causal.ema20)}) with ATR14 ${fmtPrice(causal.atr14)}.`;
  } else if (intent === "sizing_risk") {
    const eq = input.account?.equity;
    const cap = marginGuard.max_safe_risk_pct;
    const stopDist = causal ? causal.atr14 * 1.25 : 0;
    const riskCash = typeof eq === "number" && eq > 0 ? eq * (cap / 100) : null;
    groundedAnswer =
      riskCash !== null
        ? `Margin Shield is ${marginGuard.status} (safe risk cap ${cap.toFixed(2)}% = $${riskCash.toFixed(2)} max risk on $${eq!.toFixed(0)} equity).${stopDist > 0 ? ` With 1.25×ATR stop distance of ${fmtPrice(stopDist)}, size so stop-out stays under $${riskCash.toFixed(2)}.` : ""}${SIZE_NOTE}`
        : `Margin Shield is ${marginGuard.status} with a safe risk cap of ${cap.toFixed(2)}% per trade (${marginGuard.note}).${stopDist > 0 ? ` Current 1.25×ATR stop distance is ${fmtPrice(stopDist)}.` : ""}${SIZE_NOTE}`;
  } else if (causal) {
    groundedAnswer =
      action === "WAIT"
        ? `${input.symbol} ${input.tf} is WAIT${waitWhy}. Price (${fmtPrice(causal.lastClose)}) sits ${trendDir} EMA20 (${fmtPrice(causal.ema20)}). Wait for a clean break above ${fmtPrice(causal.longEntry)} (Long) or below ${fmtPrice(causal.shortEntry)} (Short) — say "draw entry lines" to plot them.`
        : `${action} bias on ${input.symbol} ${input.tf} at ${confPct}% confidence (Buy ${buyPct}% / Sell ${sellPct}% via ${primaryExpert}). Price is ${trendDir} EMA20 (${fmtPrice(causal.ema20)}) with ATR14 ${fmtPrice(causal.atr14)}.`;
  } else {
    groundedAnswer = `WAIT on ${input.symbol} ${input.tf}: ${noView ?? "I don't have enough price history to judge it."}`;
  }

  // TradeLM is not asked for words here: on real headlines it wrote broken text such as
  // "ons and eng5 eng and engers", and no check on the words can make its claims true.
  const explanation = groundedAnswer;

  const bullets: string[] = [
    `On-device verdict: ${action} on ${input.symbol} (${input.tf} · ${input.track})${held ?? noView ? ` — ${held ?? noView}` : ` (Buy ${buyPct}% / Sell ${sellPct}% / Flat ${flatPct}%) via ${primaryExpert}.`}`,
    `Margin Shield: ${marginGuard.status} — ${marginGuard.note}`,
  ];
  if (causal) {
    bullets.push(
      `Structure: Last ${fmtPrice(causal.lastClose)} · EMA20 ${fmtPrice(causal.ema20)} · ATR14 ${fmtPrice(causal.atr14)} · 20-bar range ${fmtPrice(causal.swingLow20)}–${fmtPrice(causal.swingHigh20)}.`,
    );
  }
  const tiltKnown = typeof input.account?.consecutiveLosses === "number";
  bullets.push(`Guards: Tilt ${tiltKnown ? (tilt?.level ?? "not checked") : "not checked"} · Macro, Tail, Exec and the news calendar not checked`);
  if (news) {
    bullets.push(`NewsPulse: ${news.sentiment} (vol shock ${Math.round(news.vol_shock_prob * 100)}%, half-life ${news.half_life_hours.toFixed(1)}h)`);
  }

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
      macro_regime: null,
      tilt_guard: tiltKnown ? tilt : null,
      tail_risk: null,
      exec_cost: null,
      news_pulse: news,
    },
    specialists,
    explanation,
    answer: explanation,
    bullets,
    levels,
    intent,
    chart_actions: chartActions,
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
