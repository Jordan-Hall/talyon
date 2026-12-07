// What the AI on a member's own computer may suggest, checked here again. The
// words come from these fields, never from the AI's own. The same rules as the
// phone (hub/OwnComputers.kt).
import type { CandleBar, ChartDrawing } from "./chart-math";
import { marketKey, readDrawings, readLive, writeDrawings, writeLive, type Extra } from "./liveChart";
import type { Timeframe } from "./bars";
import { loadedStudies, OWN_STUDIES } from "./studies";

export type Suggestion =
  | { kind: "study"; key: string; name: string }
  | { kind: "chart"; symbol: string; timeframe: Timeframe }
  | { kind: "level"; symbol: string; price: number; label: string }
  | { kind: "shape"; symbol: string; zone: boolean; price: number; price2: number; time: number | null; time2: number | null; label: string }
  | { kind: "alert"; symbol: string; price: number }
  | { kind: "order"; symbol: string; buy: boolean; entry: number; stop: number; target: number }
  | { kind: "pine_script"; title: string; source: string; overlay: boolean };

/** The indicators this chart draws itself. */
export const STUDIES: Record<string, string> = {
  ema20: "EMA 20", ema50: "EMA 50", ema200: "EMA 200", sma20: "SMA 20", bollinger: "Bollinger bands",
  vwap: "VWAP", supertrend: "SuperTrend", rsi: "RSI 14", macd: "MACD", atr: "ATR 14",
};
/** Those and the engine's, once it has loaded. */
export function allStudies(): Record<string, string> {
  const engine = loadedStudies()?.catalogue ?? [];
  return { ...STUDIES, ...Object.fromEntries(engine.filter((s) => s.listed && !OWN_STUDIES.includes(s.key)).map((s) => [s.key, s.name])) };
}
const PANES = ["rsi", "macd", "atr"];
const TIMEFRAMES: readonly string[] = ["M1", "M5", "M15", "M30", "H1", "H4", "D1"];

export function readSuggestion(name: string, args: unknown, symbols: readonly string[]): Suggestion | null {
  const a: Record<string, unknown> = args && typeof args === "object" ? (args as Record<string, unknown>) : {};
  const word = (k: string) => (typeof a[k] === "string" ? a[k].trim() : "");
  const price = (k: string) => (typeof a[k] === "number" && Number.isFinite(a[k]) && a[k] > 0 ? a[k] : null);
  const time = (k: string) => (Number.isInteger(a[k]) && (a[k] as number) > 0 && (a[k] as number) < 4_102_444_800 ? (a[k] as number) : null);
  const market = () => {
    const said = word("symbol");
    if (!said) return null;
    const exact = symbols.find((s) => s.toUpperCase() === said.toUpperCase());
    if (exact) return exact;
    const near = symbols.filter((s) => marketKey(s) === marketKey(said));
    return near.length === 1 ? near[0]! : null;
  };
  // eslint-disable-next-line no-control-regex
  const label = word("label").replace(/[\u0000-\u001f\u007f-\u009f]/g, "").slice(0, 60);
  if (name === "propose_study") {
    const said = word("study").toLowerCase();
    const hit = Object.entries(allStudies()).find(([k, n]) => k === said || n.toLowerCase() === said);
    return hit ? { kind: "study", key: hit[0], name: hit[1] } : null;
  }
  if (name === "propose_pine_script") {
    // eslint-disable-next-line no-control-regex
    const title = word("title").replace(/[\u0000-\u001f\u007f-\u009f]/g, "").slice(0, 60) || "AI Pine Script";
    const source = typeof a.source === "string" ? a.source.trim() : "";
    const overlay = typeof a.overlay === "boolean" ? a.overlay : true;
    return source.length > 0 && source.length <= 24_000 ? { kind: "pine_script", title, source, overlay } : null;
  }
  const symbol = market();
  if (!symbol) return null;
  const p = price("price");
  switch (name) {
    case "propose_chart": {
      const timeframe = word("timeframe");
      return TIMEFRAMES.includes(timeframe) ? { kind: "chart", symbol, timeframe: timeframe as Timeframe } : null;
    }
    case "propose_drawing": {
      const kind = word("kind");
      if (p === null) return null;
      if (kind === "level") return { kind: "level", symbol, price: p, label };
      const price2 = price("price2");
      const t1 = time("time");
      const t2 = time("time2");
      if (price2 === null || (kind !== "zone" && kind !== "trend")) return null;
      if (kind === "trend" && (t1 === null || t2 === null || t1 === t2)) return null;
      return { kind: "shape", symbol, zone: kind === "zone", price: p, price2, time: t1, time2: t2, label };
    }
    case "propose_alert":
      return p === null ? null : { kind: "alert", symbol, price: p };
    case "propose_order": {
      const side = word("side");
      const [entry, stop, target] = [price("entry"), price("stop"), price("target")];
      if ((side !== "buy" && side !== "sell") || entry === null || stop === null || target === null) return null;
      const buy = side === "buy";
      return (buy ? stop < entry && entry < target : target < entry && entry < stop) ? { kind: "order", symbol, buy, entry, stop, target } : null;
    }
    default:
      return null;
  }
}

export function suggestionWords(s: Suggestion, price: (symbol: string, v: number) => string): string {
  switch (s.kind) {
    case "study": return `Add ${s.name} to the chart`;
    case "chart": return `Show ${s.symbol} on ${s.timeframe}`;
    case "level": return `Draw a level on ${s.symbol} at ${price(s.symbol, s.price)}${s.label && `: ${s.label}`}`;
    case "shape": return `Draw a ${s.zone ? "zone" : "trend line"} on ${s.symbol} from ${price(s.symbol, s.price)} to ${price(s.symbol, s.price2)}${s.label && `: ${s.label}`}`;
    case "alert": return `Alert when ${s.symbol} reaches ${price(s.symbol, s.price)}`;
    case "order": return `${s.buy ? "Buy" : "Sell"} ${s.symbol} at ${price(s.symbol, s.entry)}, stop ${price(s.symbol, s.stop)}, target ${price(s.symbol, s.target)}`;
    case "pine_script": return `Add Pine script "${s.title}" to the chart (${s.overlay ? "overlay" : "indicator pane"})`;
  }
}

/** The button says what happens. An order is only ever drawn. */
export const suggestionAction = (s: Suggestion) =>
  ({ study: "Add it", chart: "Show it", level: "Draw it", shape: "Draw it", alert: "Add the alert", order: "Draw the plan", pine_script: "Add to chart" })[s.kind];

/** The shared chart settings with this suggestion in them; null when it changes none of them. */
export function applyToChart(extra: Extra, s: Suggestion, id: string, color: string, nowSec: number): Extra | null {
  if (s.kind === "study") {
    const before = readLive(extra);
    const after = PANES.includes(s.key)
      ? { ...before, oscPane: s.key as typeof before.oscPane }
      : Object.hasOwn(before.overlays, s.key)
        ? { ...before, overlays: { ...before.overlays, [s.key]: true } }
        : { ...before, studies: [...new Set([...before.studies, s.key])].sort() };
    return writeLive(extra, before, after);
  }
  const draw = (d: Omit<ChartDrawing, "id" | "color">, symbol: string) => {
    const before = readDrawings(extra, symbol);
    return writeDrawings(extra, symbol, before, [...before, { ...d, id, color }]);
  };
  if (s.kind === "level") return draw({ tool: "hline", points: [{ time: nowSec, price: s.price }], ...(s.label ? { text: s.label } : {}) }, s.symbol);
  if (s.kind === "shape")
    return draw({
      tool: s.zone ? "rect" : "trend_line",
      points: [{ time: s.time ?? nowSec - 86_400, price: s.price }, { time: s.time2 ?? nowSec, price: s.price2 }],
      ...(s.label ? { text: s.label } : {}),
    }, s.symbol);
  if (s.kind === "order")
    return draw({
      tool: s.buy ? "long_position" : "short_position",
      points: [s.entry, s.stop, s.target].map((price) => ({ time: nowSec, price })),
    }, s.symbol);
  return null;
}

/** What the computer's AI is shown: this chart and nothing else. */
export function chartContext(symbol: string, timeframe: string, bars: readonly CandleBar[], extra: Extra) {
  const live = readLive(extra);
  return {
    symbol,
    timeframe,
    candles_are: "time (unix seconds), open, high, low, close, tick volume; oldest first, and the last one may still be forming",
    candles: bars.slice(-200).map((b) => [b.time, b.open, b.high, b.low, b.close, b.volume ?? 0]),
    indicators_available: allStudies(),
    indicators_showing: [...Object.entries(live.overlays).filter(([k, on]) => on && k in STUDIES).map(([k]) => k), ...(live.oscPane === "none" ? [] : [live.oscPane]), ...live.studies],
  };
}
