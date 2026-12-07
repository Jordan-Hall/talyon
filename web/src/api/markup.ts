import {
  array,
  bool,
  DecodeError,
  nullable,
  num,
  object,
  oneOf,
  str,
  unknownValue,
  withDefault,
  type Decoder,
  type Infer,
} from "./decode";
import type { Hub } from "./hub";
import { Problem, request, seg } from "./http";
import {watchHubMarkups} from './markup-stream';

function chartReview(version: number): string {
  if (!Number.isSafeInteger(version) || version <= 0) throw new DecodeError('chart review', 'positive safe chart version');
  return `expected_version=${version}`;
}

const owner = object({ id: num, name: str });
const chartFields = object({
  id: num,
  owner,
  symbol: str,
  timeframe: str,
  visibility: oneOf(["private", "brand", "followers"]),
  live: bool,
  version: num,
  copying: withDefault(bool, false),
});
export const chartDecoder: Decoder<Infer<typeof chartFields>> = (value, path) => {
  const chart = chartFields(value, path);
  if (!Number.isSafeInteger(chart.id) || chart.id <= 0
    || !Number.isSafeInteger(chart.owner.id) || chart.owner.id <= 0
    || !Number.isSafeInteger(chart.version) || chart.version < 0
    || !/^[A-Z0-9._#-]{1,20}$/.test(chart.symbol)
    || !['M1', 'M5', 'M15', 'M30', 'H1', 'H4', 'D1'].includes(chart.timeframe)) {
    throw new DecodeError(path, 'positive safe chart/owner identities and whole-number version');
  }
  return chart;
};
const chartCatalogueFields = object({charts: array(chartDecoder)});
export const chartCatalogueDecoder: Decoder<Infer<typeof chartCatalogueFields>> = (value, path) => {
  const catalogue = chartCatalogueFields(value, path);
  if (new Set(catalogue.charts.map(chart => chart.id)).size !== catalogue.charts.length) throw new DecodeError(path, 'unique chart identifiers');
  return catalogue;
};
const point: Decoder<[number, number]> = (v, p) => {
  if (!Array.isArray(v) || v.length !== 2)
    throw new DecodeError(p, "time and price");
  return [num(v[0], `${p}[0]`), num(v[1], `${p}[1]`)];
};
const drawingFields = object({
  id: str,
  kind: str,
  shape: oneOf(["hline", "hray", "trend_line", "ray", "rect", "text"]),
  points: array(point),
  text: str,
  colour: nullable(str),
  width: num,
  alert: bool,
  timeframe: str,
  estimated: withDefault(bool, false),
});
export const drawingDecoder: Decoder<Infer<typeof drawingFields>> = (value, path) => {
  const drawing = drawingFields(value, path);
  const needed = ['rect', 'ray', 'trend_line'].includes(drawing.shape) ? 2 : 1;
  if (!/^[A-Za-z0-9_-]{1,64}$/.test(drawing.id) || drawing.points.length !== needed
    || drawing.points.some(([time, price]) => !Number.isSafeInteger(time) || time < 946684800 || time > 4102444800 || price <= 0 || price >= 1e9)
    || drawing.width < 0.5 || drawing.width > 10
    || (drawing.colour !== null && !/^#[0-9a-f]{6}$/i.test(drawing.colour))
    || [...drawing.text].length > 200 || /[\u0000-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/u.test(drawing.text)
    || (drawing.alert && (drawing.shape === 'rect' || drawing.shape === 'text'))
    || !['', 'M1', 'M5', 'M15', 'M30', 'H1', 'H4', 'D1'].includes(drawing.timeframe.trim().toUpperCase())) {
    throw new DecodeError(path, 'valid Hub drawing geometry and metadata');
  }
  return {...drawing, timeframe: drawing.timeframe.trim().toUpperCase()};
};
const chartDetailFields = object({
  chart: chartDecoder,
  drawings: array(drawingDecoder),
  copying: bool,
  version: num,
});
export const chartDetailDecoder: Decoder<Infer<typeof chartDetailFields>> = (value, path) => {
  const detail = chartDetailFields(value, path);
  if (!Number.isSafeInteger(detail.version) || detail.version < 0 || detail.chart.version !== detail.version
    || new Set(detail.drawings.map(drawing => drawing.id)).size !== detail.drawings.length) {
    throw new DecodeError(path, 'consistent chart identity, version and drawing identifiers');
  }
  return detail;
};
export const scriptDecoder = object({
  id: num,
  owner,
  name: str,
  description: str,
  visibility: oneOf(["private", "brand", "followers", "public"]),
  version: num,
  installed: bool,
  mine: withDefault(bool, false),
  language: withDefault(str, "rhai"),
  kind: withDefault(str, "indicator"),
  access_tier: withDefault(str, "open"),
  price_cents: withDefault(num, 0),
  trial_days: withDefault(num, 0),
  category: withDefault(str, "General"),
  tags: withDefault(str, ""),
  boosts: withDefault(num, 0),
  avg_rating: withDefault(num, 0),
  install_count: withDefault(num, 0),
  can_read_source: withDefault(bool, true),
  entitled: withDefault(bool, true),
  verified_backtest: withDefault(unknownValue, null),
});
export type ScriptInputs = Record<string, string | number | boolean>;
export const scriptInputsDecoder: Decoder<ScriptInputs> = (v, p) => {
  if (v === null || typeof v !== "object" || Array.isArray(v))
    throw new DecodeError(p, "script inputs");
  const result: ScriptInputs = {};
  for (const [key, value] of Object.entries(v)) {
    if (typeof value === "string" || typeof value === "boolean")
      result[key] = value;
    else result[key] = num(value, `${p}.${key}`);
  }
  return result;
};
export const scriptDetailDecoder = object({
  script: scriptDecoder,
  source: nullable(str),
  install: withDefault(nullable(scriptInputsDecoder), null),
  versions: array(object({ version: num, created_ms: num })),
});
export type SharedChart = Infer<typeof chartDecoder>;
export type SharedDrawing = Infer<typeof drawingDecoder>;
export type Script = Infer<typeof scriptDecoder>;

export class Markup {
  private readonly context: object;
  constructor(private readonly hub: Hub) {this.context = hub.session.reviewContext;}
  watchMarkups(changed: () => void): () => void { return watchHubMarkups(this.hub, changed); }
  async charts(symbol?: string) {
    return (
      await this.hub.call(
        `/v1/charts${symbol ? `?symbol=${seg(symbol)}` : ""}`,
        chartCatalogueDecoder,
      )
    ).charts;
  }
  async chart(id: number) {
    if (!Number.isSafeInteger(id) || id <= 0) throw new DecodeError('chart.id', 'positive safe chart identifier');
    const detail = await this.hub.call(`/v1/charts/${seg(id)}`, chartDetailDecoder);
    if (detail.chart.id !== id) throw new DecodeError('chart.id', 'requested chart identifier');
    return detail;
  }
  createChart(body: {
    symbol: string;
    timeframe: string;
    visibility: SharedChart["visibility"];
    live: boolean;
  }) {
    return this.hub.call("/v1/charts", object({ chart: chartDecoder }), {
      method: "POST",
      body,
    });
  }
  updateChart(
    id: number,
    body: {
      visibility: SharedChart["visibility"];
      live: boolean;
      timeframe: string;
    },
    expectedVersion: number,
  ) {
    const review = chartReview(expectedVersion);
    const response: Decoder<{chart: SharedChart}> = (value, path) => {
      const result = object({chart: chartDecoder})(value, path);
      if (result.chart.id !== id || result.chart.version <= expectedVersion
        || result.chart.visibility !== body.visibility || result.chart.live !== body.live
        || result.chart.timeframe !== body.timeframe.trim().toUpperCase()) throw new DecodeError(path, 'requested chart settings and advanced version');
      return result;
    };
    return this.hub.call(
      `/v1/charts/${seg(id)}?${review}`,
      response,
      { method: "PATCH", body },
    );
  }
  deleteChart(id: number, expectedVersion: number) {
    return this.hub.call(`/v1/charts/${seg(id)}?${chartReview(expectedVersion)}`, unknownValue, {
      method: "DELETE",
    });
  }
  async copyChart(id: number, copying: boolean, expectedVersion: number) {
    if (!Number.isSafeInteger(id) || id <= 0) throw new DecodeError('chart.id','positive safe chart identifier');
    if (this.hub.session.reviewContext !== this.context) throw new Problem('Your session changed. Refresh the shared library.');
    const path = `/v1/charts/${seg(id)}/copy${copying ? `?${chartReview(expectedVersion)}` : ''}`;
    const result = await this.hub.session.authedOnce(token => request(path,unknownValue,{method:copying?'PUT':'DELETE',token}),this.context);
    if (this.hub.session.reviewContext !== this.context) throw new Problem('Your session changed. Refresh the shared library.');
    return result;
  }
  async drawing(
    chart: number,
    id: string,
    body: {
      shape: SharedDrawing["shape"];
      points: [number, number][];
      text: string;
      colour: string;
      width: number;
      alert: boolean;
      timeframe: string;
    },
    expectedVersion: number,
  ) {
    const review = chartReview(expectedVersion);
    if (!Number.isSafeInteger(chart) || chart <= 0 || !/^[A-Za-z0-9_-]{1,64}$/.test(id)) throw new DecodeError('drawing', 'valid chart and drawing identifiers');
    drawingDecoder({...body, id, kind: 'manual', estimated: false}, 'drawing');
    const response: Decoder<{drawing: SharedDrawing; version: number}> = (value, path) => {
      const result = object({drawing: drawingDecoder, version: num})(value, path);
      const saved = result.drawing;
      if (!Number.isSafeInteger(result.version) || result.version <= expectedVersion || saved.id !== id
        || saved.shape !== body.shape || saved.text !== body.text || saved.width !== body.width
        || saved.colour?.toUpperCase() !== body.colour.toUpperCase() || saved.alert !== body.alert
        || saved.timeframe !== body.timeframe.trim().toUpperCase() || saved.points.length !== body.points.length
        || saved.points.some((point, index) => point[0] !== body.points[index]?.[0] || point[1] !== body.points[index]?.[1])) throw new DecodeError(path, 'requested drawing save and whole-number version');
      return result;
    };
    return this.hub.call(
      `/v1/charts/${seg(chart)}/drawings/${seg(id)}?${review}`,
      response,
      { method: "PUT", body },
    );
  }
  async deleteDrawing(chart: number, id: string, expectedVersion: number) {
    const review = chartReview(expectedVersion);
    if (!Number.isSafeInteger(chart) || chart <= 0 || !/^[A-Za-z0-9_-]{1,64}$/.test(id)) throw new DecodeError('drawing', 'valid chart and drawing identifiers');
    const response: Decoder<{deleted: string; version: number}> = (value, path) => {
      const result = object({deleted: str, version: num})(value, path);
      if (result.deleted !== id || !Number.isSafeInteger(result.version) || result.version <= expectedVersion) throw new DecodeError(path, 'requested deletion and advanced whole-number version');
      return result;
    };
    return this.hub.call(
      `/v1/charts/${seg(chart)}/drawings/${seg(id)}?${review}`,
      response,
      { method: "DELETE" },
    );
  }
  async follows() {
    return this.hub.call(
      "/v1/follows",
      object({ following: array(owner), followers: num }),
    );
  }
  async providers() {
    return (
      await this.hub.call(
        "/v1/providers",
        object({
          providers: array(
            object({ id: num, name: str, following: bool, charts: num }),
          ),
        }),
      )
    ).providers;
  }
  follow(id: number, following: boolean) {
    return this.hub.call(`/v1/follows/${seg(id)}`, unknownValue, {
      method: following ? "PUT" : "DELETE",
    });
  }
  async scripts(scope: "all" | "mine" | "installed", q: string) {
    return (
      await this.hub.call(
        `/v1/scripts?scope=${scope}&q=${seg(q)}`,
        object({ scripts: array(scriptDecoder) }),
      )
    ).scripts;
  }
  script(id: number) {
    return this.hub.call(`/v1/scripts/${seg(id)}`, scriptDetailDecoder);
  }
  saveScript(
    id: number | null,
    body: {
      name: string;
      description: string;
      source: string;
      visibility: Script["visibility"];
      language?: "pine" | "rhai";
      kind?: "indicator" | "strategy";
      access_tier?: "open" | "protected" | "paid" | "invite_only";
      price_cents?: number;
      trial_days?: number;
      category?: string;
      tags?: string;
    },
  ) {
    return this.hub.call(
      id === null ? "/v1/scripts" : `/v1/scripts/${seg(id)}`,
      scriptDetailDecoder,
      { method: id === null ? "POST" : "PATCH", body },
    );
  }
  async marketplace(params: {
    q?: string;
    category?: string;
    kind?: string;
    sort?: string;
    verified_only?: boolean;
  } = {}) {
    const qs = new URLSearchParams();
    if (params.q?.trim()) qs.set("q", params.q.trim());
    if (params.category && params.category !== "All") qs.set("category", params.category);
    if (params.kind && params.kind !== "all") qs.set("kind", params.kind);
    if (params.sort) qs.set("sort", params.sort);
    if (params.verified_only) qs.set("verified_only", "true");
    const suffix = qs.toString() ? `?${qs.toString()}` : "";
    return (
      await this.hub.call(
        `/v1/scripts/marketplace${suffix}`,
        object({ scripts: array(scriptDecoder) }),
      )
    ).scripts;
  }
  boostScript(id: number, rating = 5, review = "") {
    return this.hub.call(`/v1/scripts/${seg(id)}/boost`, unknownValue, {
      method: "POST",
      body: { rating, review },
    });
  }
  unboostScript(id: number) {
    return this.hub.call(`/v1/scripts/${seg(id)}/boost`, unknownValue, {
      method: "DELETE",
    });
  }
  startScriptTrial(id: number) {
    return this.hub.call(`/v1/scripts/${seg(id)}/trial`, unknownValue, {
      method: "POST",
      body: {},
    });
  }
  runHubScript(id: number, body: Record<string, unknown>) {
    return this.hub.call(`/v1/scripts/${seg(id)}/run`, unknownValue, {
      method: "POST",
      body,
    });
  }
  backtestHubScript(id: number, body: Record<string, unknown>) {
    return this.hub.call(`/v1/scripts/${seg(id)}/backtest`, unknownValue, {
      method: "POST",
      body,
    });
  }
  verifyHubScript(id: number, body: Record<string, unknown>) {
    return this.hub.call(`/v1/scripts/${seg(id)}/verify`, unknownValue, {
      method: "POST",
      body,
    });
  }
  examples() {
    return this.hub.call("/v1/scripts/examples", unknownValue);
  }
  deleteScript(id: number) {
    return this.hub.call(`/v1/scripts/${seg(id)}`, unknownValue, {
      method: "DELETE",
    });
  }
  forkScript(id: number) {
    return this.hub.call(`/v1/scripts/${seg(id)}/fork`, scriptDetailDecoder, {
      method: "POST",
      body: {},
    });
  }
  installScript(id: number, installed: boolean, inputs: ScriptInputs = {}) {
    return this.hub.call(`/v1/scripts/${seg(id)}/install`, unknownValue, {
      method: installed ? "PUT" : "DELETE",
      body: installed ? { inputs } : undefined,
    });
  }
  scriptVersion(id: number, version: number) {
    return this.hub.call(
      `/v1/scripts/${seg(id)}/versions/${seg(version)}`,
      object({ source: str }),
    );
  }
}
