// Cross-platform Cloud-Synced Chart Views & Layouts (`GET/PUT /v1/me/chart-workspace`).
// Shares the exact same JSON schema across Web, Android, and Desktop so every
// device sees and quick-opens the exact same saved chart views.

import { type ChartBox, parseBox, parseStudyBoxes } from "./chartBox";
import { parseStudySettings, type StudySettings } from "./studySettings";
import type { Hub } from "../api/hub";
import { num, object, str, unknownValue } from "../api/decode";
import { HubError, seg } from "../api/http";
import type { Timeframe } from "./bars";
import type { ChartDrawing, ChartStyle, ScaleMode } from "./chart-math";
import { DEFAULT_ATM_TEMPLATES, parseAtmTemplates, type AtmTemplate } from "./atm";
import { DEFAULT_MARKET } from "../trading/markets";

export type ChartLayoutId = "1" | "2h" | "2v" | "1+2" | "2x2";

export interface ChartPaneConfig {
  id: string;
  symbol: string;
  timeframe: Timeframe;
}

export interface SavedViewOverlays {
  ema20: boolean;
  ema50: boolean;
  ema200: boolean;
  sma20: boolean;
  bollinger: boolean;
  vwap: boolean;
  supertrend: boolean;
  levels: boolean;
}

export interface SavedChartWindow {
  symbol: string;
  timeframe: Timeframe;
  monitor?: string;
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface SavedChartView {
  id: string;
  name: string;
  symbol: string;
  timeframe: Timeframe;
  style: ChartStyle;
  scaleMode: ScaleMode;
  overlays: SavedViewOverlays;
  oscPane: "none" | "rsi" | "macd" | "atr";
  volumeDock: "right" | "left" | "bottom" | "off";
  /** Where volume along the bottom was moved to. */
  volumeBox?: ChartBox | null;
  /** Lower studies moved onto the chart, by key. */
  studyBoxes?: Record<string, ChartBox>;
  drawings: ChartDrawing[];
  updatedMs: number;
  /** The engine's studies, by key. Older views have none. */
  studies?: string[];
  /** What a study is set to, where that is not its usual setting. */
  studySettings?: StudySettings;
  /** Studies that are on the chart but not drawn. */
  hidden?: string[];
  /** Custom Pine scripts attached to this saved chart (with enabled/hidden state & inputs). */
  pineScripts?: SavedPineChartScript[];
  /** Multi-window desktop and pop-out positions remembered per monitor (owner, 29 Nov). */
  windows?: SavedChartWindow[];
}

export interface SavedPineChartScript {
  id: string;
  title: string;
  source: string;
  inputs: Record<string, unknown>;
  enabled: boolean;
  overlay: boolean;
}

export interface ChartWorkspaceState {
  version: number;
  activeViewId: string | null;
  views: SavedChartView[];
  activeAtmId: string;
  atmTemplates: AtmTemplate[];
  pineScripts: SavedPineChartScript[];
  extra: Record<string, unknown>;
}

const VALID_TF = new Set<Timeframe>(["M1", "M5", "M15", "M30", "H1", "H4", "D1"]);
const VALID_STYLE = new Set<ChartStyle>([
  "candles",
  "hollow",
  "heikin_ashi",
  "bars",
  "line",
  "area",
  "renko",
  "range",
  "tpo",
]);
const VALID_SCALE = new Set<ScaleMode>(["linear", "log", "percent", "indexed100", "inverted"]);
const VALID_OSC = new Set<"none" | "rsi" | "macd" | "atr">(["none", "rsi", "macd", "atr"]);
const VALID_VOL = new Set<"right" | "left" | "bottom" | "off">(["right", "left", "bottom", "off"]);

export const DEFAULT_OVERLAYS: SavedViewOverlays = {
  ema20: true,
  ema50: false,
  ema200: false,
  sma20: false,
  bollinger: false,
  vwap: false,
  supertrend: false,
  levels: true,
};

function asObj(v: unknown): Record<string, unknown> {
  return v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : {};
}

function parseView(raw: unknown): SavedChartView | null {
  const o = asObj(raw);
  const id = typeof o.id === "string" && o.id.trim() ? o.id.trim() : "";
  const name = typeof o.name === "string" && o.name.trim() ? o.name.trim() : "";
  const symbol = typeof o.symbol === "string" && o.symbol.trim() ? o.symbol.trim().toUpperCase() : DEFAULT_MARKET;
  if (!id || !name) return null;

  const tfRaw = typeof o.timeframe === "string" ? o.timeframe.toUpperCase() : "M15";
  const timeframe: Timeframe = VALID_TF.has(tfRaw as Timeframe) ? (tfRaw as Timeframe) : "M15";

  const styleRaw = typeof o.style === "string" ? o.style : "candles";
  const style: ChartStyle = VALID_STYLE.has(styleRaw as ChartStyle) ? (styleRaw as ChartStyle) : "candles";

  const scaleRaw = typeof o.scaleMode === "string" ? o.scaleMode : "linear";
  const scaleMode: ScaleMode = VALID_SCALE.has(scaleRaw as ScaleMode) ? (scaleRaw as ScaleMode) : "linear";

  const oscRaw = typeof o.oscPane === "string" ? o.oscPane : "none";
  const oscPane = VALID_OSC.has(oscRaw as "none" | "rsi" | "macd" | "atr")
    ? (oscRaw as "none" | "rsi" | "macd" | "atr")
    : "none";

  const volRaw = typeof o.volumeDock === "string" ? o.volumeDock : "right";
  const volumeDock = VALID_VOL.has(volRaw as "right" | "left" | "bottom" | "off")
    ? (volRaw as "right" | "left" | "bottom" | "off")
    : "right";

  const ov = asObj(o.overlays);
  const overlays: SavedViewOverlays = {
    ema20: typeof ov.ema20 === "boolean" ? ov.ema20 : DEFAULT_OVERLAYS.ema20,
    ema50: typeof ov.ema50 === "boolean" ? ov.ema50 : DEFAULT_OVERLAYS.ema50,
    ema200: typeof ov.ema200 === "boolean" ? ov.ema200 : DEFAULT_OVERLAYS.ema200,
    sma20: typeof ov.sma20 === "boolean" ? ov.sma20 : DEFAULT_OVERLAYS.sma20,
    bollinger: typeof ov.bollinger === "boolean" ? ov.bollinger : DEFAULT_OVERLAYS.bollinger,
    vwap: typeof ov.vwap === "boolean" ? ov.vwap : DEFAULT_OVERLAYS.vwap,
    supertrend: typeof ov.supertrend === "boolean" ? ov.supertrend : DEFAULT_OVERLAYS.supertrend,
    levels: typeof ov.levels === "boolean" ? ov.levels : DEFAULT_OVERLAYS.levels,
  };

  const drawings = Array.isArray(o.drawings) ? (o.drawings as ChartDrawing[]).slice(0, 120) : [];
  const updatedMs = typeof o.updatedMs === "number" && Number.isFinite(o.updatedMs) ? o.updatedMs : Date.now();

  const studies = Array.isArray(o.studies) ? { studies: o.studies.filter((k): k is string => typeof k === "string" && /^\w+$/.test(k)).slice(0, 40) } : {};
  const hidden = Array.isArray(o.hidden) ? { hidden: o.hidden.filter((k): k is string => typeof k === "string").slice(0, 80) } : {};
  const rawViewPine = Array.isArray(o.pineScripts) ? o.pineScripts : Array.isArray(o.pine_scripts) ? o.pine_scripts : null;
  const pineScripts = rawViewPine
    ? {
        pineScripts: rawViewPine
          .map(parsePineScript)
          .filter((p): p is SavedPineChartScript => p !== null)
          .slice(0, 24),
      }
    : {};
  const rawWindows = Array.isArray(o.windows) ? o.windows : null;
  const windows = rawWindows
    ? {
        windows: rawWindows
          .map(parseWindow)
          .filter((w): w is SavedChartWindow => w !== null)
          .slice(0, 16),
      }
    : {};
  const box = parseBox(o.volumeBox);
  const volumeBox = box ? { volumeBox: box } : {};
  const boxes = parseStudyBoxes(o.studyBoxes);
  const studyBoxes = Object.keys(boxes).length > 0 ? { studyBoxes: boxes } : {};
  const own = parseStudySettings(o.studySettings);
  const studySettings = Object.keys(own).length > 0 ? { studySettings: own } : {};
  const { studySettings: _ss, studies: _, hidden: _h, volumeBox: _vb, studyBoxes: _sb, pineScripts: _ps, pine_scripts: _ps2, windows: _w, ...others } = o;
  // What another app keeps in a view stays in it.
  return { ...others, id, name, symbol, timeframe, style, scaleMode, overlays, oscPane, volumeDock, drawings, updatedMs, ...volumeBox, ...studyBoxes, ...studySettings, ...studies, ...hidden, ...pineScripts, ...windows };
}

function parseWindow(raw: unknown): SavedChartWindow | null {
  const o = asObj(raw);
  const symbol = typeof o.symbol === "string" && o.symbol.trim() ? o.symbol.trim().toUpperCase() : "";
  const x = typeof o.x === "number" && Number.isFinite(o.x) ? Math.round(o.x) : null;
  const y = typeof o.y === "number" && Number.isFinite(o.y) ? Math.round(o.y) : null;
  const width = typeof o.width === "number" && Number.isFinite(o.width) && o.width > 0 ? Math.round(o.width) : null;
  const height = typeof o.height === "number" && Number.isFinite(o.height) && o.height > 0 ? Math.round(o.height) : null;
  if (!symbol || x === null || y === null || width === null || height === null) return null;
  const tfRaw = typeof o.timeframe === "string" ? o.timeframe.toUpperCase() : "M15";
  const timeframe: Timeframe = VALID_TF.has(tfRaw as Timeframe) ? (tfRaw as Timeframe) : "M15";
  const monitor = typeof o.monitor === "string" && o.monitor.trim() ? o.monitor.trim() : undefined;
  return monitor ? { symbol, timeframe, monitor, x, y, width, height } : { symbol, timeframe, x, y, width, height };
}

export function parsePineScript(raw: unknown): SavedPineChartScript | null {
  const o = asObj(raw);
  const id = typeof o.id === "string" && o.id.trim() ? o.id.trim() : "";
  const title = typeof o.title === "string" && o.title.trim() ? o.title.trim() : "";
  const source = typeof o.source === "string" ? o.source : "";
  if (!id || !source.trim()) return null;
  return {
    id,
    title: title || "Pine Script",
    source,
    inputs: asObj(o.inputs),
    enabled: typeof o.enabled === "boolean" ? o.enabled : true,
    overlay: typeof o.overlay === "boolean" ? o.overlay : true,
  };
}

export function decodeWorkspacePayload(version: number, raw: unknown): ChartWorkspaceState {
  const obj = asObj(raw);
  const viewsRaw = Array.isArray(obj.views) ? obj.views : [];
  const views = viewsRaw.map(parseView).filter((v): v is SavedChartView => v !== null);
  const activeViewId =
    typeof obj.activeViewId === "string" && views.some((v) => v.id === obj.activeViewId)
      ? obj.activeViewId
      : null;
  const atmTemplates = parseAtmTemplates(obj.atmTemplates);
  const activeAtmId =
    typeof obj.activeAtmId === "string" && atmTemplates.some((a) => a.id === obj.activeAtmId)
      ? obj.activeAtmId
      : (atmTemplates[0]?.id ?? DEFAULT_ATM_TEMPLATES[0]!.id);
  const pineRaw = Array.isArray(obj.pine_scripts) ? obj.pine_scripts : [];
  const pineScripts = pineRaw
    .map(parsePineScript)
    .filter((p): p is SavedPineChartScript => p !== null)
    .slice(0, 24);
  const extra: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(obj)) {
    if (
      k !== "views" &&
      k !== "activeViewId" &&
      k !== "atmTemplates" &&
      k !== "activeAtmId" &&
      k !== "pine_scripts"
    ) {
      extra[k] = v;
    }
  }
  return { version, activeViewId, views, activeAtmId, atmTemplates, pineScripts, extra };
}

export function encodeWorkspacePayload(state: ChartWorkspaceState): Record<string, unknown> {
  return {
    ...state.extra,
    activeViewId: state.activeViewId,
    views: state.views.slice(0, 40),
    activeAtmId: state.activeAtmId,
    atmTemplates: state.atmTemplates.slice(0, 20),
    pine_scripts: state.pineScripts.slice(0, 24),
  };
}

const workspaceRespDecoder = object({
  workspace: object({
    version: num,
    updated_ms: num,
    workspace: unknownValue,
  }),
});

export async function fetchChartWorkspace(hub: Hub): Promise<ChartWorkspaceState> {
  const resp = await hub.call("/v1/me/chart-workspace", workspaceRespDecoder);
  return decodeWorkspacePayload(resp.workspace.version, resp.workspace.workspace);
}

/**
 * Saves the chart workspace with optimistic concurrency and one automatic 409
 * conflict merge retry so simultaneous edits on phone + web never lose views.
 */
export async function saveChartWorkspace(
  hub: Hub,
  next: ChartWorkspaceState,
  merge?: (latest: ChartWorkspaceState) => ChartWorkspaceState,
): Promise<ChartWorkspaceState> {
  const attempt = async (state: ChartWorkspaceState) => {
    const resp = await hub.call("/v1/me/chart-workspace", workspaceRespDecoder, {
      method: "PUT",
      body: {
        base_version: state.version,
        workspace: encodeWorkspacePayload(state),
      },
    });
    return decodeWorkspacePayload(resp.workspace.version, resp.workspace.workspace);
  };

  try {
    return await attempt(next);
  } catch (err) {
    if (err instanceof HubError && err.status === 409) {
      const latest = await fetchChartWorkspace(hub);
      const merged = merge ? merge(latest) : { ...next, version: latest.version };
      return await attempt({ ...merged, version: latest.version });
    }
    throw err;
  }
}

export function summarizeViewIndicators(v: SavedChartView): string {
  const tags: string[] = [];
  if (v.overlays.ema20) tags.push("EMA20");
  if (v.overlays.ema50) tags.push("EMA50");
  if (v.overlays.ema200) tags.push("EMA200");
  if (v.overlays.sma20) tags.push("SMA20");
  if (v.overlays.bollinger) tags.push("BB");
  if (v.overlays.vwap) tags.push("VWAP");
  if (v.overlays.supertrend) tags.push("ST");
  if (v.oscPane !== "none") tags.push(v.oscPane.toUpperCase());
  const studies = v.studies?.length ?? 0;
  if (studies > 0) tags.push(studies === 1 ? "1 study" : `${studies} studies`);
  const scripts = v.pineScripts?.length ?? 0;
  if (scripts > 0) tags.push(scripts === 1 ? "1 script" : `${scripts} scripts`);
  if (v.drawings.length > 0) tags.push(`${v.drawings.length} draw`);
  return tags.length > 0 ? tags.join(" · ") : "Clean price action";
}

const shareRespDecoder = object({
  slug: str,
  title: str,
  url_path: str,
  created_ms: num,
});

const sharedViewDecoder = object({
  slug: str,
  owner_name: str,
  title: str,
  view: unknownValue,
  created_ms: num,
});

export interface SharedChartSnapshot {
  slug: string;
  ownerName: string;
  title: string;
  createdMs: number;
  view: SavedChartView;
}

/** Publish a brand-scoped read-only chart view snapshot (`/chart?view=<slug>`). */
export async function shareChartView(
  hub: Hub,
  title: string,
  view: SavedChartView,
): Promise<{ slug: string; urlPath: string }> {
  const resp = await hub.call("/v1/charts/share-view", shareRespDecoder, {
    method: "POST",
    body: { title, view },
  });
  return { slug: resp.slug, urlPath: resp.url_path };
}

/** Fetch a brand-scoped shared chart view snapshot by slug. */
export async function fetchSharedChartView(hub: Hub, slug: string): Promise<SharedChartSnapshot | null> {
  const resp = await hub.call(`/v1/charts/shared/${seg(slug)}`, sharedViewDecoder);
  const parsed = parseView(resp.view);
  if (!parsed) return null;
  return {
    slug: resp.slug,
    ownerName: resp.owner_name,
    title: resp.title,
    createdMs: resp.created_ms,
    view: parsed,
  };
}
