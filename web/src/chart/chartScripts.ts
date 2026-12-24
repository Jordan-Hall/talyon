// The scripts a member can put on the chart: their own, kept with the chart
// settings every app shares, and ones installed from the marketplace, which
// the hub runs so their code is never sent here.
import { useCallback, useEffect, useMemo, useState } from "react";

import type { Hub } from "../api/hub";
import { friendlyError } from "../api/http";
import { Markup, type Script, type ScriptInputs } from "../api/markup";
import type { CandleBar } from "./chart-math";
import type { FoundScript, ScriptInput, ScriptRun, ScriptShelf } from "./ChartControls";
import type { Extra } from "./liveChart";
import type { InstalledScript, PineVisualOverlay } from "./UnifiedChart";
import { parsePineScript, type SavedPineChartScript } from "./workspace";

const MAX_SHELF = 24;
/** Scripts taken off the chart, newest first. They stay in My scripts. */
export const readShelf = (extra: Extra): SavedPineChartScript[] =>
  (Array.isArray(extra.pine_off) ? extra.pine_off : []).map(parsePineScript).filter((s): s is SavedPineChartScript => s !== null).slice(0, MAX_SHELF);

/** `extra` with these put on the shelf, and those now on the chart taken from it. */
export function shelve(extra: Extra, off: SavedPineChartScript[], onChart: SavedPineChartScript[]): Extra {
  const was = readShelf(extra);
  const skip = new Set([...off, ...onChart].map((s) => s.id));
  const next = [...off, ...was.filter((s) => !skip.has(s.id))].slice(0, MAX_SHELF);
  return off.length === 0 && next.length === was.length ? extra : { ...extra, pine_off: next };
}

const HUB = "hub-";
export const hubScriptId = (id: string): number | null => (id.startsWith(HUB) && /^\d+$/.test(id.slice(HUB.length)) ? Number(id.slice(HUB.length)) : null);

const list = (v: unknown) => (Array.isArray(v) ? v : []);
const chartOf = (v: unknown): Record<string, unknown> => (v && typeof v === "object" ? (v as Record<string, unknown>) : {});

function readRun(id: string, title: string, chart: Record<string, unknown>): { run: ScriptRun; overlay: PineVisualOverlay | null } {
  const inputs = list(chart.inputs).map(chartOf).filter((i) => typeof i.name === "string").map((i): ScriptInput => ({
    name: String(i.name), kind: String(i.kind ?? "string"), value: i.value ?? i.default,
    options: Array.isArray(i.options) ? i.options.map(String) : undefined,
  }));
  if (chart.error) {
    const e = chartOf(chart.error);
    const words = typeof e.message === "string" ? e.message : "it could not be run";
    return { run: { inputs, problem: typeof e.line === "number" && e.line > 0 ? `line ${e.line}: ${words}` : words }, overlay: null };
  }
  return {
    run: { inputs },
    overlay: {
      id,
      title: String(chart.title ?? title),
      overlay: chart.overlay !== false,
      plots: list(chart.plots), shapes: list(chart.shapes), hlines: list(chart.hlines), bgcolors: list(chart.bgcolors),
      barcolors: list(chart.barcolors), lines: list(chart.lines), boxes: list(chart.boxes), labels: list(chart.labels), tables: list(chart.tables),
    } as PineVisualOverlay,
  };
}

const found = (s: Script, mine: boolean): FoundScript => ({
  id: `${HUB}${s.id}`,
  name: s.name,
  about: mine
    ? `${s.kind}, published by you`
    : [s.owner.name, s.avg_rating > 0 ? `★ ${s.avg_rating.toFixed(1)}` : "not rated yet", s.verified_backtest ? "✓ verified" : "▲ not verified"].join(", "),
  on: s.installed,
  action: s.entitled ? (mine ? "Add" : "Install") : s.trial_days > 0 ? `Start ${s.trial_days} day trial` : "Install",
});

/** Runs every script that is on the chart, and finds more to add. */
export function useChartScripts({ hub, member, own, shelf, symbol, timeframe, bars }: {
  hub: Hub; member: number | null; own: SavedPineChartScript[]; shelf: SavedPineChartScript[]; symbol: string; timeframe: string; bars: readonly CandleBar[];
}) {
  const api = useMemo(() => new Markup(hub), [hub]);
  const [installed, setInstalled] = useState<InstalledScript[]>([]);
  const [overlays, setOverlays] = useState<PineVisualOverlay[]>([]);
  const [runs, setRuns] = useState<Record<string, ScriptRun>>({});

  const refresh = useCallback(async () => {
    if (member === null) return setInstalled((i) => (i.length > 0 ? [] : i));
    const on = await api.scripts("installed", "");
    const details = await Promise.all(on.map((s) => api.script(s.id).then((d) => d.install, () => null)));
    setInstalled(on.map((s, n) => ({ id: `${HUB}${s.id}`, title: s.name, values: details[n] ?? {} })));
  }, [api, member]);
  useEffect(() => {
    void refresh().catch(() => {});
  }, [refresh]);

  useEffect(() => {
    const active = own.filter((s) => s.enabled);
    if (active.length + installed.length === 0) {
      setOverlays((o) => (o.length > 0 ? [] : o));
      return;
    }
    if (bars.length < 2) return;
    let alive = true;
    const candles = bars.map((b) => ({ time: b.time, open: b.open, high: b.high, low: b.low, close: b.close, volume: b.volume ?? 0 }));
    const request = { symbol, tf: timeframe, bars: candles };
    const jobs = [
      ...active.map(async (s) => readRun(s.id, s.title, await hub.call("/v1/pine/run", chartOf, { method: "POST", body: { ...request, source: s.source, inputs: s.inputs } }))),
      ...installed.map(async (s) => readRun(s.id, s.title, chartOf(chartOf(await api.runHubScript(hubScriptId(s.id)!, { ...request, inputs: s.values })).result))),
    ];
    const ids = [...active, ...installed].map((s) => s.id);
    void Promise.allSettled(jobs).then((done) => {
      if (!alive) return;
      setOverlays(done.flatMap((d) => (d.status === "fulfilled" && d.value.overlay ? [d.value.overlay] : [])));
      // One that could not be reached keeps the settings it had.
      setRuns((was) => ({
        ...was,
        ...Object.fromEntries(done.map((d, n) => [ids[n]!, d.status === "fulfilled" ? d.value.run : { inputs: was[ids[n]!]?.inputs ?? [], problem: friendlyError(d.reason) }])),
      }));
    });
    return () => {
      alive = false;
    };
  }, [hub, api, own, installed, symbol, timeframe, bars]);

  const find = useCallback(
    async (query: string): Promise<ScriptShelf> => {
      const q = query.toLowerCase();
      const has = (s: SavedPineChartScript) => s.title.toLowerCase().includes(q);
      const kept = [
        ...own.filter(has).map((s): FoundScript => ({ id: s.id, name: s.title, about: "Yours, on the chart", on: true, action: "Add" })),
        ...shelf.filter(has).map((s): FoundScript => ({ id: s.id, name: s.title, about: "Yours, not on the chart", on: false, action: "Add" })),
      ];
      if (member === null) return { mine: kept, market: [] };
      const [mine, market] = await Promise.all([api.scripts("mine", query), api.marketplace({ q: query, sort: "trending" })]);
      return { mine: [...kept, ...mine.map((s) => found(s, true))], market: market.filter((s) => !s.mine).slice(0, 12).map((s) => found(s, false)) };
    },
    // Installing changes what is found.
    [api, member, own, shelf, installed],
  );
  const install = useCallback(
    async (id: number, on: boolean) => {
      if (on) {
        const { script } = await api.script(id);
        if (!script.entitled && script.trial_days > 0) await api.startScriptTrial(id);
      }
      await api.installScript(id, on);
      await refresh();
    },
    [api, refresh],
  );
  const setValues = useCallback(
    async (id: number, values: Record<string, unknown>) => {
      await api.installScript(id, true, values as ScriptInputs);
      setInstalled((all) => all.map((s) => (s.id === `${HUB}${id}` ? { ...s, values } : s)));
    },
    [api],
  );
  return { installed, overlays, runs, find, install, setValues, refresh };
}
