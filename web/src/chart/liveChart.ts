// The chart as it is right now (studies, style, compare, drawings), in the
// chart-workspace keys every app shares. `indicators`, `sub_charts`,
// `line_chart` and `volume_placement` are the Android app's own keys and stay
// in its format; the others were added for the rest:
//   chart_style, chart_scale, chart_compare, chart_levels, rust_studies, drawings,
//   chart_volume_box, chart_study_boxes (by the study's name without its period),
//   chart_study_settings (by study: only what is not its usual number),
//   chart_trade_bar (top, bottom, chart or hidden),
//   chart_hidden (studies and scripts that are on the chart but not drawn),
//   chart_show (each kind of line, by name; one that is missing is shown)
// Times in `drawings` are UTC seconds. Writing changes only what differs from
// `before`, so two devices editing at once keep each other's changes.

import type { ChartDrawing, ChartStyle, ScaleMode } from "./chart-math";
import { TRADE_BAR_PLACES, type TradeBarPlace } from "./chartOrder";
import { type ChartBox, parseBox, parseStudyBoxes } from "./chartBox";
import { ownSpec, parseStudySettings, type StudySettings } from "./studySettings";
import { DEFAULT_OVERLAYS, type SavedViewOverlays } from "./workspace";

/** What the Layout sheet can turn off. */
export const SHOWN = ["switches", "tools", "trades", "alerts", "drawings", "quotes", "grid", "countdown", "crosshair",
  "range", "warn_stuck", "warn_shuts", "warn_tiny", "warn_range", "warn_range_4", "warn_range_24"] as const;
export type Shown = (typeof SHOWN)[number];
/** Shown only when turned on. */
export const OPT_IN: readonly Shown[] = ["range", "warn_tiny", "warn_range", "warn_range_4", "warn_range_24"];
/** Only where the range may be shown at all. */
export const NEEDS_RANGE: readonly Shown[] = ["range", "warn_range", "warn_range_4", "warn_range_24"];
export const SHOW_ALL = Object.fromEntries(SHOWN.map((k) => [k, !OPT_IN.includes(k)])) as Record<Shown, boolean>;

export interface LiveChart {
  overlays: SavedViewOverlays;
  oscPane: "none" | "rsi" | "macd" | "atr";
  volumeDock: "right" | "left" | "bottom" | "off";
  /** Where volume along the bottom was moved to. Null: its standard place. */
  volumeBox: ChartBox | null;
  /** Lower studies moved onto the chart, by key. One that is not here has its own pane. */
  studyBoxes: Record<string, ChartBox>;
  /** Where Buy and Sell are. Null: wherever suits the screen. */
  tradeBar: TradeBarPlace | null;
  style: ChartStyle;
  scaleMode: ScaleMode;
  compare: string;
  /** The engine's studies, by key, in order. */
  studies: string[];
  /** What a study is set to, where that is not its usual setting. */
  settings: StudySettings;
  /** On the chart but not drawn, by key ("ema20", "rsi", "volume", "script:<id>"), in order. */
  hidden: string[];
  show: Record<Shown, boolean>;
}

export type Extra = Record<string, unknown>;

export const DEFAULT_LIVE: LiveChart = {
  overlays: DEFAULT_OVERLAYS,
  oscPane: "none",
  volumeDock: "right",
  volumeBox: null,
  studyBoxes: {},
  tradeBar: null,
  style: "candles",
  scaleMode: "linear",
  compare: "",
  studies: [],
  settings: {},
  hidden: [],
  show: SHOW_ALL,
};

const INDICATOR: [keyof SavedViewOverlays, string][] = [
  ["ema20", "ema"],
  ["ema50", "ema"],
  ["ema200", "ema"],
  ["sma20", "sma"],
  ["bollinger", "bb"],
  ["vwap", "vwap"],
];
/** As the phone writes it, with the length it is set to: ema:34. */
const tokenOf = (k: keyof SavedViewOverlays, kind: string, settings: StudySettings) => `${kind}:${k === "vwap" ? 1 : ownSpec(settings, k).period}`;
const averages = (c: Pick<LiveChart, "overlays" | "settings">) => [...new Set(INDICATOR.filter(([k]) => c.overlays[k]).map(([k, kind]) => tokenOf(k, kind, c.settings)))];
const paneToken = (c: Pick<LiveChart, "oscPane" | "settings">) =>
  c.oscPane === "none" ? "" : c.oscPane === "macd" ? "macd:14" : `${c.oscPane}:${ownSpec(c.settings, c.oscPane).period}`;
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
  const settings = parseStudySettings(extra.chart_study_settings);
  const overlays = { ...DEFAULT_OVERLAYS };
  if (on) for (const [k, kind] of INDICATOR) overlays[k] = on.includes(tokenOf(k, kind, settings));
  if (Array.isArray(extra.rust_studies)) overlays.supertrend = extra.rust_studies.includes("supertrend");
  if (typeof extra.chart_levels === "boolean") overlays.levels = extra.chart_levels;
  const paneAs = tokens(extra.sub_charts)?.find((t) => /^(rsi|macd|atr)(:|$)/.test(t));
  const pane = paneAs?.split(":")[0];
  // The phone may have given it another length.
  const length = Number(paneAs?.split(":")[1]);
  if ((pane === "rsi" || pane === "atr") && Number.isInteger(length) && length > 0 && length <= 500) {
    if (length === 14) delete settings[pane];
    else settings[pane] = { period: length };
  }
  const saved = typeof extra.chart_style === "string" && STYLES.includes(extra.chart_style) ? (extra.chart_style as ChartStyle) : "candles";
  const line = typeof extra.line_chart === "boolean" ? extra.line_chart : isLine(saved);
  const dock = typeof extra.volume_placement === "string" ? extra.volume_placement.toLowerCase() : "";
  return {
    overlays,
    oscPane: (pane as LiveChart["oscPane"] | undefined) ?? "none",
    volumeDock: ["right", "left", "bottom", "off"].includes(dock) ? (dock as LiveChart["volumeDock"]) : DEFAULT_LIVE.volumeDock,
    volumeBox: parseBox(extra.chart_volume_box),
    studyBoxes: parseStudyBoxes(extra.chart_study_boxes),
    tradeBar: TRADE_BAR_PLACES.find((p) => p === extra.chart_trade_bar) ?? null,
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
    settings,
    hidden: [...new Set(texts(extra.chart_hidden))].sort(),
    show: Object.fromEntries(SHOWN.map((k) => [k, OPT_IN.includes(k) ? obj(extra.chart_show)[k] === true : obj(extra.chart_show)[k] !== false])) as Record<Shown, boolean>,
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
  const were = averages(before), are = averages(after);
  if (!same(were, are)) {
    const list = (tokens(extra.indicators) ?? were).filter((t) => !were.includes(t) || are.includes(t));
    next.indicators = [...list, ...are.filter((t) => !list.includes(t))].join(",");
  }
  if (!same(before.settings, after.settings)) {
    const all = { ...obj(extra.chart_study_settings) };
    for (const k of new Set([...Object.keys(before.settings), ...Object.keys(after.settings)])) {
      if (same(before.settings[k], after.settings[k])) continue;
      if (after.settings[k]) all[k] = after.settings[k];
      else delete all[k];
    }
    next.chart_study_settings = all;
  }
  if (before.overlays.supertrend !== after.overlays.supertrend) {
    const rest = texts(extra.rust_studies).filter((s) => s !== "supertrend");
    next.rust_studies = after.overlays.supertrend ? [...rest, "supertrend"] : rest;
  }
  if (before.overlays.levels !== after.overlays.levels) next.chart_levels = after.overlays.levels;
  if (paneToken(before) !== paneToken(after)) {
    const rest = (tokens(extra.sub_charts) ?? []).filter((t) => {
      const kind = t.split(":")[0];
      return kind !== before.oscPane && kind !== after.oscPane;
    });
    // First, so it is the one every single-pane app shows.
    next.sub_charts = [paneToken(after), ...rest].filter(Boolean).join(",");
  }
  if (before.volumeDock !== after.volumeDock) next.volume_placement = after.volumeDock;
  if (!same(before.volumeBox, after.volumeBox)) next.chart_volume_box = after.volumeBox;
  if (!same(before.studyBoxes, after.studyBoxes)) {
    const boxes = { ...obj(extra.chart_study_boxes) };
    for (const k of new Set([...Object.keys(before.studyBoxes), ...Object.keys(after.studyBoxes)])) {
      const box = after.studyBoxes[k];
      if (same(before.studyBoxes[k], box)) continue;
      if (box) boxes[k] = box;
      else delete boxes[k];
    }
    next.chart_study_boxes = boxes;
  }
  if (before.tradeBar !== after.tradeBar) next.chart_trade_bar = after.tradeBar;
  if (before.style !== after.style) {
    next.chart_style = after.style;
    next.line_chart = isLine(after.style);
  }
  if (before.scaleMode !== after.scaleMode) next.chart_scale = after.scaleMode;
  if (before.compare !== after.compare) next.chart_compare = after.compare;
  if (!same(before.hidden, after.hidden)) {
    const rest = texts(extra.chart_hidden).filter((k) => !before.hidden.includes(k) || after.hidden.includes(k));
    next.chart_hidden = [...new Set([...rest, ...after.hidden.filter((k) => !before.hidden.includes(k))])];
  }
  const flipped = SHOWN.filter((k) => before.show[k] !== after.show[k]);
  if (flipped.length > 0) next.chart_show = { ...obj(extra.chart_show), ...Object.fromEntries(flipped.map((k) => [k, after.show[k]])) };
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
