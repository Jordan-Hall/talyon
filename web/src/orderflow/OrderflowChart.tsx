// The order-flow chart: candles from our zero-licence KedgeChart engine with
// the liquidity heatmap drawn behind them, bubbles, best bid/ask and marks
// drawn over them, and the delta pane underneath. All layers share one frame loop.

import { useEffect, useRef, useState } from "react";
import { createKedgeChart, type KedgeCandleSeries, type KedgeChart } from "../chart/kedge-chart";

import type { DirectionColours } from "./colour";
import type { OrderflowStore } from "./store";
import type { OrderflowSettings } from "./settings";
import { drawCvd } from "./render/cvd";
import { HeatLayer } from "./render/heatmap";
import { FrameLoop } from "./render/loop";
import { drawOverlay, hitAt, type Hit } from "./render/overlay";
import { browserCanvas, fitCanvas, type Coords, type Ctx } from "./render/surface";
import { chartCoords } from "./render/chart-coords";
import { sizeToLots } from "./words";

export interface ChartProps {
  /** The store to draw: live, or the replay's. */
  store: OrderflowStore;
  /** Subscribe to changes of that store. */
  onChange: (fn: () => void) => () => void;
  offset: number;
  decimals: number;
  settings: OrderflowSettings;
  colours: DirectionColours;
  dark: boolean;
  /** Developing point of control to draw: [ms, order-flow price]. */
  devPoc: readonly [number, number][] | null;
  /** Told the visible time range whenever it changes (for the profile). */
  onVisible?: (range: { from: number; to: number } | null) => void;
}

function context(c: HTMLCanvasElement | null): Ctx | null {
  return (c?.getContext("2d") as Ctx | null) ?? null;
}

export function OrderflowChart(p: ChartProps) {
  const box = useRef<HTMLDivElement>(null);
  const chartEl = useRef<HTMLDivElement>(null);
  const heatEl = useRef<HTMLCanvasElement>(null);
  const overEl = useRef<HTMLCanvasElement>(null);
  const cvdEl = useRef<HTMLCanvasElement>(null);
  const props = useRef(p);
  props.current = p;
  const hits = useRef<Hit[]>([]);
  const [tip, setTip] = useState<{ x: number; y: number; text: string } | null>(null);
  const [frameMs, setFrameMs] = useState(0);

  useEffect(() => {
    const el = chartEl.current, container = box.current;
    if (!el || !container) return;
    const chart: KedgeChart = createKedgeChart(el, {
      showGrid: false,
      rightOffset: 4,
      showOhlcHud: false,
      showLastPriceLine: false,
    });
    const series: KedgeCandleSeries = chart.candles();
    series.applyOptions({ priceLineVisible: false });
    const heat = new HeatLayer(browserCanvas);
    let starts: number[] = [];
    let barsRev = -1, offsetKey = "", storeRef: OrderflowStore | null = null, colourKey = "";
    let visKey = "";

    const draw = () => {
      const q = props.current;
      const s = q.store;
      const meta = s.meta;
      // Candles: hollow up, filled down, so direction is not colour alone.
      const ck = `${q.colours.up}${q.colours.down}${q.colours.text}`;
      if (ck !== colourKey) {
        colourKey = ck;
        chart.applyOptions({ textColor: q.colours.muted, precision: q.decimals });
        series.applyOptions({ upColor: "rgba(0,0,0,0)", downColor: q.colours.down, borderUpColor: q.colours.up, borderDownColor: q.colours.down, wickUpColor: q.colours.up, wickDownColor: q.colours.down, borderVisible: true, precision: q.decimals });
      }
      const ok = `${q.offset.toFixed(2)}:${meta?.pd}`;
      if (meta && (s.rev.bars !== barsRev || ok !== offsetKey || s !== storeRef)) {
        const pd = 10 ** meta.pd;
        const data = s.bars.filter((b) => b.o !== null && b.h !== null && b.l !== null && b.c !== null).map((b) => ({
          time: b.t / 1000, open: b.o! / pd + q.offset, high: b.h! / pd + q.offset, low: b.l! / pd + q.offset, close: b.c! / pd + q.offset,
        }));
        starts = data.map((d) => d.time * 1000);
        series.setData(data);
        if (storeRef !== s) chart.timeScale().scrollToRealTime();
        barsRev = s.rev.bars; offsetKey = ok; storeRef = s;
      }
      const ts = chart.timeScale();
      const plotW = ts.width(), plotH = chart.paneHeight();
      const dpr = window.devicePixelRatio || 1;
      const heatCtx = context(heatEl.current), overCtx = context(overEl.current), cvdCtx = context(cvdEl.current);
      if (!meta || !heatCtx || !overCtx || !heatEl.current || !overEl.current) return;
      if (!fitCanvas(heatEl.current, heatCtx, plotW, plotH, dpr) || !fitCanvas(overEl.current, overCtx, plotW, plotH, dpr)) return;
      const barMs = meta.bar_ms;
      const coords: Coords = chartCoords(chart, series, starts, barMs, plotW, plotH);
      const vis = coords.visible();
      const vk = vis ? `${Math.round(vis.from / 1000)}:${Math.round(vis.to / 1000)}` : "";
      if (vk !== visKey) { visKey = vk; q.onVisible?.(vis); }
      const set = q.settings;
      const lotScale = (x: number) => sizeToLots(x, meta);
      heat.sync(s, { fixed: set.scale === "fixed" ? { lo: lotScale(set.fixedLo), hi: lotScale(set.fixedHi) } : null });
      heatCtx.clearRect(0, 0, plotW, plotH);
      const pd = 10 ** meta.pd;
      heat.draw(heatCtx, coords, (pr) => pr / pd + q.offset, barMs);
      overCtx.clearRect(0, 0, plotW, plotH);
      hits.current = drawOverlay(overCtx, coords, { meta, heat: s.heat, trades: s.trades, marks: s.marks, ...(q.devPoc ? { devPoc: q.devPoc } : {}) }, {
        colours: q.colours, offset: q.offset, decimals: q.decimals, bubbleMin: set.bubbleMin, largeLot: set.largeLot, showMarks: set.marks,
      });
      if (cvdCtx && cvdEl.current && fitCanvas(cvdEl.current, cvdCtx, plotW, 140, dpr)) {
        drawCvd(cvdCtx, coords, plotW, 140, { meta, bars: s.bars, heat: s.heat }, q.colours);
      }
    };
    const loop = new FrameLoop(draw, props.current.settings.fpsCap);
    const invalidate = () => loop.invalidate();
    chart.timeScale().subscribeVisibleLogicalRangeChange(invalidate);
    chart.timeScale().subscribeSizeChange(invalidate);
    chart.subscribeCrosshairMove(invalidate);
    // Dragging the price scale fires no chart event: redraw on pointer and wheel.
    container.addEventListener("pointermove", invalidate);
    container.addEventListener("wheel", invalidate, { passive: true });
    const unsub = { current: props.current.onChange(invalidate) };
    let watched = props.current.onChange;
    const rewatch = setInterval(() => {
      // The store (live or replay) may change; follow the newest subscription.
      if (props.current.onChange !== watched) { unsub.current(); watched = props.current.onChange; unsub.current = watched(invalidate); }
      loop.setCap(props.current.settings.fpsCap);
      setFrameMs(loop.meanMs());
      invalidate();
    }, 1000);
    invalidate();
    return () => {
      clearInterval(rewatch);
      unsub.current();
      loop.stop();
      container.removeEventListener("pointermove", invalidate);
      container.removeEventListener("wheel", invalidate);
      chart.remove();
    };
  }, []);

  return (
    <div className="of-chart">
      <div
        className="of-chart-main"
        ref={box}
        onMouseMove={(e) => {
          const r = e.currentTarget.getBoundingClientRect();
          const x = e.clientX - r.left, y = e.clientY - r.top;
          const h = hitAt(hits.current, x, y);
          setTip((old) => {
            if (!h) return old ? null : old;
            const text = h.text();
            return old && old.text === text && old.x === h.x ? old : { x: h.x, y: h.y, text };
          });
        }}
        onMouseLeave={() => setTip(null)}
      >
        <canvas className="of-layer of-heat" ref={heatEl} aria-hidden="true" />
        <div className="of-layer of-candles" ref={chartEl} role="img" aria-label="Order-flow chart: candles, resting-order heatmap, volume bubbles and marks" />
        <canvas className="of-layer of-over" ref={overEl} aria-hidden="true" />
        {tip && (
          <div className="of-tip" role="tooltip" style={{ left: `${Math.round(tip.x + 12)}px`, top: `${Math.round(tip.y + 12)}px` }}>
            {tip.text}
          </div>
        )}
      </div>
      <canvas className="of-cvd" ref={cvdEl} aria-label="Delta per bar, cumulative delta and resting bid/ask imbalance" role="img" />
      <p className="of-legend">
        Heat: resting orders, dark blue thin → yellow heavy · ● ▲ filled bubble: mostly bought · ○ ▼ ring: mostly sold · solid line: best bid · dashed line: best ask · hollow candle rose, filled candle fell
        {frameMs > 0 && <span className="of-muted"> · drawing {frameMs.toFixed(1)} ms a frame</span>}
      </p>
    </div>
  );
}
