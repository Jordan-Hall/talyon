// The chart as it is right now (studies, style, compare, drawings), in the
// chart-workspace keys every app shares. `indicators`, `sub_charts`,
// `line_chart` and `volume_placement` are the Android app's own keys and stay
// in its format; the others were added for the rest:
//   chart_style, chart_scale, chart_compare, chart_levels, rust_studies, drawings
// Times in `drawings` are UTC seconds. Writing changes only what differs from
// `before`, so two devices editing at once keep each other's changes.

import type { ChartDrawing, ChartStyle, ScaleMode } from "./chart-math";
import { DEFAULT_OVERLAYS, type SavedViewOverlays } from "./workspace";

export interface LiveChart {
  overlays: SavedViewOverlays;
  oscPane: "none" | "rsi" | "macd" | "atr";
  volumeDock: "right" | "left" | "bottom" | "off";
  style: ChartStyle;
  scaleMode: ScaleMode;
  compare: string;
  /** The engine's studies, by key, in order. */
  studies: string[];
}

export type Extra = Record<string, unknown>;

export const DEFAULT_LIVE: LiveChart = {
  overlays: DEFAULT_OVERLAYS,
  oscPane: "none",
  volumeDock: "right",
  style: "candles",
  scaleMode: "linear",
  compare: "",
  studies: [],
};

const INDICATOR: [keyof SavedViewOverlays, string][] = [
  ["ema20", "ema:20"],
  ["ema50", "ema:50"],
  ["ema200", "ema:200"],
  ["sma20", "sma:20"],
  ["bollinger", "bb:20"],
  ["vwap", "vwap:1"],
];
const PANE = { none: "", rsi: "rsi:14", macd: "macd:14", atr: "atr:14" } as const;
// Panes the phone already kept in `sub_charts`. The engine draws them here.
const PANE_STUDY: Record<string, string> = { stoch: "stoch:14", adx: "adx:14", cvd: "cvd:1" };
// Shown elsewhere on this chart.
const NOT_HERE = ["supertrend", "tpo"];
const STYLES = ["candles", "hollow", "heikin_ashi", "bars", "line", "area", "renko", "range", "tpo"];
const isLine = (s: string) => s === "line" || s === "area";
const MAX_DRAWINGS = 200;

const tokens = (v: unknown) => (typeof v === "string" ? v.split(",").map((t) => t.trim()).filter(Boolean) : null);
const texts = (v: unknown) => (Array.isArray(v) ? v.filter((t): t is string => typeof t === "string") : []);
const obj = (v: unknown): Extra => (v && typeof v === "object" && !Array.isArray(v) ? (v as Extra) : {});

/** Equal whatever order the keys are in: the hub stores them in its own order. */
export function same(a: unknown, b: unknown): boolean {
  const sorted = (_: string, v: unknown) =>
    v && typeof v === "object" && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).sort(([x], [y]) => (x < y ? -1 : 1))) : v;
  return JSON.stringify(a, sorted) === JSON.stringify(b, sorted);
}

/** A market's name without the broker's suffix: XAUUSD+ and XAUUSDm are XAUUSD. */
export function marketKey(symbol: string): string {
  const plain = /^[A-Z0-9]{3,}/.exec(symbol.trim())?.[0];
  return plain ?? symbol.trim().toUpperCase();
}

export function readLive(extra: Extra): LiveChart {
  const on = tokens(extra.indicators);
  const overlays = { ...DEFAULT_OVERLAYS };
  if (on) for (const [k, t] of INDICATOR) overlays[k] = on.includes(t);
  if (Array.isArray(extra.rust_studies)) overlays.supertrend = extra.rust_studies.includes("supertrend");
  if (typeof extra.chart_levels === "boolean") overlays.levels = extra.chart_levels;
  const pane = tokens(extra.sub_charts)?.map((t) => t.split(":")[0]).find((k) => k === "rsi" || k === "macd" || k === "atr");
  const saved = typeof extra.chart_style === "string" && STYLES.includes(extra.chart_style) ? (extra.chart_style as ChartStyle) : "candles";
  const line = typeof extra.line_chart === "boolean" ? extra.line_chart : isLine(saved);
  const dock = typeof extra.volume_placement === "string" ? extra.volume_placement.toLowerCase() : "";
  return {
    overlays,
    oscPane: (pane as LiveChart["oscPane"] | undefined) ?? "none",
    volumeDock: ["right", "left", "bottom", "off"].includes(dock) ? (dock as LiveChart["volumeDock"]) : DEFAULT_LIVE.volumeDock,
    // line_chart decides between a line and candles; chart_style says which of each.
    style: line === isLine(saved) ? saved : line ? "line" : "candles",
    scaleMode:
      extra.chart_scale === "log" ||
      extra.chart_scale === "percent" ||
      extra.chart_scale === "indexed100" ||
      extra.chart_scale === "inverted"
        ? extra.chart_scale
        : "linear",
    compare: typeof extra.chart_compare === "string" ? extra.chart_compare : "",
    studies: readStudies(extra),
  };
}

function readStudies(extra: Extra): string[] {
  const panes = (tokens(extra.sub_charts) ?? []).map((t) => t.split(":")[0]!).filter((k) => Object.hasOwn(PANE_STUDY, k));
  const rust = texts(extra.rust_studies).filter((k) => /^\w+$/.test(k) && !NOT_HERE.includes(k));
  // Sorted: the phone keeps them as a set, in no order of its own.
  return [...new Set([...rust, ...panes])].sort();
}

/** `extra` with the changes from `before` to `after`, and nothing else touched. */
export function writeLive(extra: Extra, before: LiveChart, after: LiveChart): Extra {
  const next: Extra = { ...extra };
  const changed = INDICATOR.filter(([k]) => before.overlays[k] !== after.overlays[k]);
  if (changed.length > 0) {
    let list = tokens(extra.indicators) ?? INDICATOR.filter(([k]) => before.overlays[k]).map(([, t]) => t);
    for (const [k, t] of changed) {
      list = list.filter((x) => x !== t);
      if (after.overlays[k]) list.push(t);
    }
    next.indicators = list.join(",");
  }
  if (before.overlays.supertrend !== after.overlays.supertrend) {
    const rest = texts(extra.rust_studies).filter((s) => s !== "supertrend");
    next.rust_studies = after.overlays.supertrend ? [...rest, "supertrend"] : rest;
  }
  if (before.overlays.levels !== after.overlays.levels) next.chart_levels = after.overlays.levels;
  if (before.oscPane !== after.oscPane) {
    const rest = (tokens(extra.sub_charts) ?? []).filter((t) => {
      const kind = t.split(":")[0];
      return kind !== before.oscPane && kind !== after.oscPane;
    });
    // First, so it is the one every single-pane app shows.
    next.sub_charts = [PANE[after.oscPane], ...rest].filter(Boolean).join(",");
  }
  if (before.volumeDock !== after.volumeDock) next.volume_placement = after.volumeDock;
  if (before.style !== after.style) {
    next.chart_style = after.style;
    next.line_chart = isLine(after.style);
  }
  if (before.scaleMode !== after.scaleMode) next.chart_scale = after.scaleMode;
  if (before.compare !== after.compare) next.chart_compare = after.compare;
  const gone = before.studies.filter((k) => !after.studies.includes(k));
  const added = after.studies.filter((k) => !before.studies.includes(k));
  if (gone.length + added.length > 0) {
    const inPane = (k: string) => Object.hasOwn(PANE_STUDY, k);
    const rust = texts(next.rust_studies);
    const sub = tokens(next.sub_charts) ?? [];
    const keptRust = rust.filter((k) => !gone.includes(k));
    const keptSub = sub.filter((t) => !gone.includes(t.split(":")[0]!));
    for (const k of added) {
      if (!inPane(k) && !keptRust.includes(k)) keptRust.push(k);
      if (inPane(k) && !keptSub.some((t) => t.split(":")[0] === k)) keptSub.push(PANE_STUDY[k]!);
    }
    if (!same(rust, keptRust)) next.rust_studies = keptRust;
    if (!same(sub, keptSub)) next.sub_charts = keptSub.join(",");
  }
  return next;
}

export function readDrawings(extra: Extra, symbol: string): ChartDrawing[] {
  const list = obj(extra.drawings)[marketKey(symbol)];
  if (!Array.isArray(list)) return [];
  return list.filter((d): d is ChartDrawing => {
    const o = obj(d);
    return (
      typeof o.id === "string" && typeof o.tool === "string" && typeof o.color === "string" && Array.isArray(o.points) && o.points.length > 0 &&
      o.points.every((p) => Number.isFinite(obj(p).time) && Number.isFinite(obj(p).price))
    );
  });
}

export function writeDrawings(extra: Extra, symbol: string, before: ChartDrawing[], after: ChartDrawing[]): Extra {
  const was = new Map(before.map((d) => [d.id, d]));
  const kept = new Set(after.map((d) => d.id));
  const removed = new Set(before.filter((d) => !kept.has(d.id)).map((d) => d.id));
  const changed = new Map(after.filter((d) => !same(was.get(d.id), d)).map((d) => [d.id, d]));
  if (removed.size === 0 && changed.size === 0) return extra;
  const all = obj(extra.drawings);
  const key = marketKey(symbol);
  const current = (Array.isArray(all[key]) ? (all[key] as unknown[]) : []).filter((d) => !removed.has(String(obj(d).id)));
  const next = current.map((d) => {
    const c = changed.get(String(obj(d).id));
    if (!c) return d;
    changed.delete(c.id);
    // The other apps' own fields (width, timeframe, locked) stay.
    return { ...obj(d), ...c };
  });
  return { ...extra, drawings: { ...all, [key]: [...next, ...changed.values()].slice(-MAX_DRAWINGS) } };
}
