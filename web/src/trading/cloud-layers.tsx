import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import {
  Trading,
  jsonObjectDecoder,
  type barDecoder,
  type Json,
} from "../api/trading";
import { list, number, text, record, type Document } from "./advanced";
import {evaluateChartScript, chartScriptForDisplay} from '../wasm/scripts';

function points(value: Json | undefined): [number, number][] {
  if (!Array.isArray(value)) return [];
  const out: [number, number][] = [];
  for (const p of value)
    if (
      Array.isArray(p) &&
      typeof p[0] === "number" &&
      typeof p[1] === "number"
    )
      out.push([p[0], p[1]]);
  return out;
}

export function CloudLayers({
  api,
  symbol,
  tf,
  bars,
  plotWidth = 1000,
  x,
  y,
  report,
}: {
  api: Trading;
  symbol: string;
  tf: string;
  bars: ReturnType<typeof barDecoder>[];
  plotWidth?: number;
  x: (time: number) => number;
  y: (price: number) => number;
  report: (e: unknown) => void;
}) {
  const subscribeMember = useCallback((changed: () => void) => api.watchMemberContext(changed), [api]);
  const memberContext = useSyncExternalStore(subscribeMember, () => api.memberContext);
  const renderedMember = useRef(memberContext);
  const [foreground, setForeground] = useState(document.visibilityState !== "hidden");
  useEffect(() => {
    const changed = () => setForeground(document.visibilityState !== "hidden");
    document.addEventListener("visibilitychange", changed);
    return () => document.removeEventListener("visibilitychange", changed);
  }, []);
  const [shared, setShared] = useState<{ owner: string; drawing: Document }[]>(
      [],
    ),
    [plots, setPlots] = useState<Document[]>([]),
    [scriptDrawings, setScriptDrawings] = useState<Document[]>([]);
  const notify = useRef<() => void>(() => {});
  const latest = useRef({bars, report});
  useEffect(() => { latest.current = {bars, report}; }, [bars, report]);
  const hasBars = bars.length > 0;
  useEffect(() => {
    renderedMember.current = memberContext;
    setShared([]);
    setPlots([]);
    setScriptDrawings([]);
  }, [api, symbol, tf, foreground, hasBars, memberContext]);
  useEffect(() => {
    if (!foreground || !symbol || !hasBars) return;
    let alive = true;
    let refreshing = false;
    let refreshAgain = false;
    let generation = 0;
    let scriptController: AbortController | undefined;
    const stopMember = api.watchMemberContext(() => {
      if (api.memberContext === memberContext) return;
      alive = false;
      scriptController?.abort();
      setShared([]); setPlots([]); setScriptDrawings([]);
    });
    const refresh = async () => {
      if (!alive) return;
      if (refreshing) { refreshAgain = true; return; }
      refreshing = true;
      const request = generation;
      try {
        await refreshShared(request);
        if (alive && request === generation) await refreshScripts(request);
      } finally {
        refreshing = false;
        if (refreshAgain && alive) { refreshAgain = false; void refresh(); }
      }
    };
    const refreshShared = async (request: number) => {
      try {
        const charts = await api.member(
          `/v1/charts?symbol=${encodeURIComponent(symbol)}`,
          jsonObjectDecoder,
        );
        const sharedDrawings: { owner: string; drawing: Document }[] = [];
        if (!alive || request !== generation) return;
        for (const chart of list(charts.charts).filter(
          (c) => (c.copying === true || c.mine === true) && c.symbol === symbol && c.timeframe === tf,
        )) {
          if (!alive || request !== generation) return;
          const detail = await api.member(
            `/v1/charts/${number(chart.id)}`,
            jsonObjectDecoder,
          );
          if (!alive || request !== generation) return;
          const context = record(detail.chart);
          const owner = record(chart.owner);
          if (
            !Number.isSafeInteger(chart.id) || number(chart.id) <= 0 ||
            !Number.isSafeInteger(owner.id) || number(owner.id) <= 0 ||
            context.id !== chart.id || record(context.owner).id !== owner.id ||
            context.symbol !== symbol || context.timeframe !== tf
          ) throw new Error("The shared chart changed while its markup was loading.");
          if (chart.mine !== true && detail.copying !== true) continue;
          for (const drawing of list(detail.drawings))
            sharedDrawings.push({
              owner: text(record(chart.owner).name),
              drawing,
            });
        }
        if (alive && request === generation) setShared(sharedDrawings);
      } catch (e) {
        if (alive && request === generation) {
          setShared([]);
          latest.current.report(e);
        }
      }
    };
    const refreshScripts = async (request: number) => {
      const currentBars = latest.current.bars;
      const controller = new AbortController();
      scriptController = controller;
      try {
        const scripts = await api.member(
          "/v1/scripts?scope=installed&q=",
          jsonObjectDecoder,
        );
        const rendered: Document[] = [],
          drawn: Document[] = [];
        for (const script of list(scripts.scripts)) {
          if (!alive || request !== generation || controller.signal.aborted) return;
          const detail = await api.member(
            `/v1/scripts/${number(script.id)}`,
            jsonObjectDecoder,
          );
          if (typeof detail.source !== "string" || typeof detail.install !== "object" || detail.install === null || Array.isArray(detail.install)) continue;
          if (!alive || request !== generation || controller.signal.aborted) return;
          if (currentBars.some(bar => !Number.isSafeInteger(bar.time))) {
            throw new Error('The chart candles contain times outside exact browser coordinates.');
          }
          const output = chartScriptForDisplay(await evaluateChartScript(JSON.stringify({
              source: detail.source,
              inputs: record(detail.install),
              symbol,
              tf,
              bars: currentBars,
            }), {signal: controller.signal}));
          if (output.error !== null && output.error !== undefined) {
            if (alive && request === generation) latest.current.report(new Error(output.error.message));
            continue;
          }
          rendered.push(...list(output.plots));
          drawn.push(...list(output.drawings));
        }
        if (alive && request === generation) {
          setPlots(rendered);
          setScriptDrawings(drawn);
        }
      } catch (e) {
        if (alive && request === generation) {
          setPlots([]);
          setScriptDrawings([]);
          latest.current.report(e);
        }
      } finally {
        if (scriptController === controller) scriptController = undefined;
      }
    };
    void refresh();
    const timer = setInterval(() => void refresh(), 15000);
    notify.current = () => {
      if (!alive) return;
      ++generation;
      scriptController?.abort();
      setShared([]); setPlots([]); setScriptDrawings([]);
      void refresh();
    };
    return () => {
      alive = false;
      stopMember();
      scriptController?.abort();
      clearInterval(timer);
    };
  }, [api, symbol, tf, hasBars, foreground, memberContext]);
  useEffect(() => {
    if (!foreground || !symbol || !hasBars) return;
    return api.watchMarkups(() => notify.current());
  }, [api, symbol, tf, foreground, hasBars, memberContext]);
  function draw(d: Document, key: string, owner?: string) {
    const drawingTimeframe = text(d.timeframe);
    if (drawingTimeframe && drawingTimeframe.toUpperCase() !== tf.toUpperCase()) return null;
    const p = points(d.points),
      a = p[0],
      b = p[1];
    if (!a) return null;
    const shape = text(d.shape) || text(d.kind),
      colour = text(d.colour) || "#b7a0ee",
      width = number(d.width) || 1;
    const provenance = d.estimated === true ? " · Estimated" : "";
    const label = (owner
      ? `${owner} · ${text(d.text) || shape}`
      : text(d.text) || shape) + provenance;
    if (shape === "hline" || shape === "hray")
      return (
        <g key={key}>
          <line
            x1={shape === "hray" ? x(a[0]) : 0}
            x2={plotWidth}
            y1={y(a[1])}
            y2={y(a[1])}
            stroke={colour}
            strokeWidth={width}
            strokeDasharray={owner ? "6 4" : undefined}
          />
          <text x="5" y={y(a[1]) - 4} fill={colour} fontSize="14">
            {label}
          </text>
        </g>
      );
    if (shape === "text")
      return (
        <text key={key} x={x(a[0])} y={y(a[1])} fill={colour} fontSize="14">
          {label}
        </text>
      );
    if (!b) return null;
    if (shape === "rect")
      return (
        <g key={key}>
        <rect
          x={Math.min(x(a[0]), x(b[0]))}
          y={Math.min(y(a[1]), y(b[1]))}
          width={Math.abs(x(a[0]) - x(b[0]))}
          height={Math.abs(y(a[1]) - y(b[1]))}
          fill={colour}
          fillOpacity=".1"
          stroke={colour}
          strokeWidth={width}
          strokeDasharray={owner ? "6 4" : undefined}
        />
        <text x={Math.min(x(a[0]), x(b[0])) + 4} y={Math.min(y(a[1]), y(b[1])) - 4} fill={colour} fontSize="14">{label}</text>
        </g>
      );
    const firstX = x(a[0]), firstY = y(a[1]);
    const secondX = x(b[0]), secondY = y(b[1]);
    const extendsRight = shape === "ray" && secondX > firstX;
    const endX = extendsRight ? plotWidth : secondX;
    const endY = extendsRight ? firstY + (endX - firstX) * (secondY - firstY) / (secondX - firstX) : secondY;
    return (
      <g key={key}>
        <line
          x1={firstX}
          x2={endX}
          y1={firstY}
          y2={endY}
          stroke={colour}
          strokeWidth={width}
          strokeDasharray={owner ? "6 4" : undefined}
        />
        <text x={x(b[0])} y={y(b[1]) - 4} fill={colour} fontSize="14">
          {label}
        </text>
      </g>
    );
  }
  if (renderedMember.current !== memberContext) return null;
  return (
    <g>
      {shared.map((d, i) => draw(d.drawing, `shared-${i}`, d.owner))}
      {scriptDrawings.map((d, i) => draw(d, `script-${i}`))}
      {plots.map((plot, i) => (
        <polyline
          key={`plot-${i}`}
          points={points(plot.points)
            .map((p) => `${x(p[0])},${y(p[1])}`)
            .join(" ")}
          fill="none"
          stroke={text(plot.colour) || "#a8dcff"}
          strokeWidth={number(plot.width) || 1}
        >
          <title>{text(plot.title)}</title>
        </polyline>
      ))}
    </g>
  );
}
