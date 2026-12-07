// The drawing tools the web chart shares with Android (Drawings.kt and
// ChartCanvas.drawDrawings): what each one draws, where a press counts as on
// it, and how it moves.

import { priceToY, type CandleBar, type ChartDrawing, type ScaleMode } from "./chart-math";

export interface DrawingGeometry {
  xOfTime: (time: number) => number;
  xOfIndex: (index: number) => number;
  minP: number;
  maxP: number;
  plotW: number;
  plotH: number;
  scaleMode: ScaleMode;
  bars: readonly CandleBar[];
}

export interface DrawingView extends DrawingGeometry {
  fmtPrice: (p: number) => string;
  withAlpha: (colour: string, alpha: number) => string;
}

type P = { x: number; y: number };

export const FIB_EXT_LEVELS = [0, 0.618, 1, 1.272, 1.618, 2, 2.618] as const;

const yOf = (v: DrawingGeometry, price: number) => priceToY(price, v.minP, v.maxP, v.plotH, v.scaleMode);

/** The y at `x` of the straight line through a and b. */
const projected = (a: P, b: P, x: number) =>
  Math.abs(b.x - a.x) < 1e-3 ? a.y : a.y + ((b.y - a.y) / (b.x - a.x)) * (x - a.x);

export function drawingPixels(d: ChartDrawing, v: DrawingGeometry): P[] {
  return d.points.map((p) => ({ x: v.xOfTime(p.time), y: yOf(v, p.price) }));
}

export function fibExtPrices(d: ChartDrawing): { ratio: number; price: number }[] {
  const [a, b, c] = d.points;
  if (!a || !b || !c) return [];
  return FIB_EXT_LEVELS.map((ratio) => ({ ratio, price: c.price + (b.price - a.price) * ratio }));
}

/** The VWAP from the candle at or after `from`, one point a candle. */
export function anchoredVwap(bars: readonly CandleBar[], from: number): { index: number; value: number }[] {
  const out: { index: number; value: number }[] = [];
  let pv = 0;
  let vol = 0;
  bars.forEach((b, index) => {
    if (b.time < from) return;
    const w = Math.max(b.volume ?? 0, 1);
    pv += ((b.high + b.low + b.close) / 3) * w;
    vol += w;
    out.push({ index, value: pv / vol });
  });
  return out;
}

/** Volume by price between two times, spread evenly over each candle's range. */
export function rangeProfile(bars: readonly CandleBar[], t1: number, t2: number, bins = 24) {
  const inside = bars.filter((b) => b.time >= Math.min(t1, t2) && b.time <= Math.max(t1, t2));
  const low = Math.min(...inside.map((b) => b.low));
  const high = Math.max(...inside.map((b) => b.high));
  const volumes = new Array<number>(bins).fill(0);
  if (inside.length === 0 || !(high > low)) return { low: 0, high: 0, volumes, poc: -1 };
  const step = (high - low) / bins;
  const binOf = (price: number) => Math.max(0, Math.min(bins - 1, Math.floor((price - low) / step)));
  for (const b of inside) {
    const first = binOf(b.low);
    const last = binOf(b.high);
    for (let i = first; i <= last; i++) {
      volumes[i] = (volumes[i] ?? 0) + Math.max(b.volume ?? 0, 1) / (last - first + 1);
    }
  }
  return { low, high, volumes, poc: volumes.indexOf(Math.max(...volumes)) };
}

/** Draws the tools this file owns. False when the chart draws the tool itself. */
export function drawTool(ctx: CanvasRenderingContext2D, d: ChartDrawing, v: DrawingView): boolean {
  const [a, b, c] = drawingPixels(d, v);
  const line = (p: P, q: P) => {
    ctx.beginPath();
    ctx.moveTo(p.x, p.y);
    ctx.lineTo(q.x, q.y);
    ctx.stroke();
  };
  switch (d.tool) {
    case "hray":
      if (a) line(a, { x: v.plotW, y: a.y });
      return true;
    case "vline":
      if (a) line({ x: a.x, y: 0 }, { x: a.x, y: v.plotH });
      return true;
    case "arrow":
      if (a && b) {
        line(a, b);
        const angle = Math.atan2(b.y - a.y, b.x - a.x);
        for (const turn of [2.6, -2.6]) {
          line(b, { x: b.x + 14 * Math.cos(angle + turn), y: b.y + 14 * Math.sin(angle + turn) });
        }
      }
      return true;
    case "ellipse":
      if (a && b) {
        ctx.fillStyle = v.withAlpha(d.color, 0.12);
        ctx.beginPath();
        ctx.ellipse((a.x + b.x) / 2, (a.y + b.y) / 2, Math.abs(b.x - a.x) / 2, Math.abs(b.y - a.y) / 2, 0, 0, Math.PI * 2);
        ctx.fill();
        ctx.stroke();
      }
      return true;
    case "path":
      drawingPixels(d, v).forEach((p, i, all) => {
        const prev = all[i - 1];
        if (prev) line(prev, p);
      });
      return true;
    case "text":
      if (a) {
        ctx.fillStyle = d.color;
        ctx.fillText(d.text || "Text", a.x, a.y);
      }
      return true;
    case "channel":
      if (a && b && c) {
        const dy = c.y - projected(a, b, c.x);
        const xe = b.x >= a.x ? v.plotW : 0;
        const ye = projected(a, b, xe);
        ctx.fillStyle = v.withAlpha(d.color, 0.1);
        ctx.beginPath();
        ctx.moveTo(a.x, a.y);
        ctx.lineTo(xe, ye);
        ctx.lineTo(xe, ye + dy);
        ctx.lineTo(a.x, a.y + dy);
        ctx.closePath();
        ctx.fill();
        line(a, { x: xe, y: ye });
        line({ x: a.x, y: a.y + dy }, { x: xe, y: ye + dy });
      }
      return true;
    case "fib_ext":
      if (a && b && c) {
        ctx.setLineDash([5, 5]);
        line(a, b);
        line(b, c);
        ctx.setLineDash([]);
        const l = Math.min(a.x, c.x);
        for (const { ratio, price } of fibExtPrices(d)) {
          const y = yOf(v, price);
          if (y < 0 || y > v.plotH) continue;
          line({ x: l, y }, { x: Math.max(a.x, c.x) + 120, y });
          ctx.fillStyle = d.color;
          ctx.fillText(`${ratio.toFixed(3)} (${v.fmtPrice(price)})`, l + 4, y - 3);
        }
      }
      return true;
    case "anchored_vwap": {
      const from = d.points[0];
      if (!from || !a) return true;
      ctx.beginPath();
      anchoredVwap(v.bars, from.time).forEach((p, i) => {
        const x = v.xOfIndex(p.index);
        const y = yOf(v, p.value);
        if (i) ctx.lineTo(x, y);
        else ctx.moveTo(x, y);
      });
      ctx.stroke();
      ctx.fillStyle = d.color;
      ctx.beginPath();
      ctx.arc(a.x, a.y, 4, 0, Math.PI * 2);
      ctx.fill();
      return true;
    }
    case "frvp": {
      const [p, q] = d.points;
      if (!p || !q || !a || !b) return true;
      const profile = rangeProfile(v.bars, p.time, q.time);
      if (profile.poc < 0) return true;
      const l = Math.min(a.x, b.x);
      const w = Math.max(4, Math.abs(b.x - a.x));
      const step = (profile.high - profile.low) / profile.volumes.length;
      const most = Math.max(...profile.volumes);
      profile.volumes.forEach((vol, i) => {
        const top = yOf(v, profile.low + (i + 1) * step);
        const h = yOf(v, profile.low + i * step) - top;
        ctx.fillStyle = v.withAlpha(d.color, i === profile.poc ? 0.55 : 0.25);
        ctx.fillRect(l, top, (vol / most) * w * 0.7, Math.max(1, h - 1));
      });
      const top = yOf(v, profile.high);
      ctx.strokeRect(l, top, w, yOf(v, profile.low) - top);
      return true;
    }
    case "price_range": {
      const [p, q] = d.points;
      if (!p || !q || !a || !b) return true;
      const l = Math.min(a.x, b.x);
      const t = Math.min(a.y, b.y);
      ctx.fillStyle = v.withAlpha(d.color, 0.14);
      ctx.fillRect(l, t, Math.abs(b.x - a.x), Math.abs(b.y - a.y));
      ctx.strokeRect(l, t, Math.abs(b.x - a.x), Math.abs(b.y - a.y));
      const diff = Math.abs(q.price - p.price);
      ctx.fillStyle = d.color;
      ctx.fillText(`${v.fmtPrice(diff)} (${(p.price ? (diff / p.price) * 100 : 0).toFixed(2)}%)`, l + 6, t + 16);
      return true;
    }
    default:
      return false;
  }
}

/** How far a point is from the piece of line between a and b. */
function toSegment(p: P, a: P, b: P): number {
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const len2 = dx * dx + dy * dy;
  const t = len2 === 0 ? 0 : Math.max(0, Math.min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / len2));
  return Math.hypot(p.x - a.x - t * dx, p.y - a.y - t * dy);
}

/** Is a press at (x, y) on this drawing? */
export function hitDrawing(d: ChartDrawing, v: DrawingGeometry, x: number, y: number, tol = 8): boolean {
  const at = { x, y };
  const pts = drawingPixels(d, v);
  const [a, b, c] = pts;
  if (!a) return false;
  const inBox = (p: P, q: P) =>
    x >= Math.min(p.x, q.x) - tol && x <= Math.max(p.x, q.x) + tol && y >= Math.min(p.y, q.y) - tol && y <= Math.max(p.y, q.y) + tol;
  const onLine = (line: P[]) =>
    line.some((p, i) => {
      const prev = line[i - 1];
      return prev !== undefined && toSegment(at, prev, p) <= tol;
    });
  switch (d.tool) {
    case "hline":
      return Math.abs(y - a.y) <= tol;
    case "hray":
      return x >= a.x - tol && Math.abs(y - a.y) <= tol;
    case "vline":
      return Math.abs(x - a.x) <= tol;
    case "text":
      return inBox({ x: a.x, y: a.y - 12 }, { x: a.x + 7 * (d.text || "Text").length, y: a.y });
    case "anchored_vwap":
      return onLine([a]) || Math.hypot(x - a.x, y - a.y) <= tol
        || onLine(anchoredVwap(v.bars, d.points[0]?.time ?? 0).map((p) => ({ x: v.xOfIndex(p.index), y: yOf(v, p.value) })));
    case "path":
    case "trend_line":
    case "arrow":
      return onLine(pts);
    case "ray": {
      if (!b) return false;
      const xe = b.x >= a.x ? v.plotW : 0;
      return onLine([a, { x: xe, y: projected(a, b, xe) }]);
    }
    case "channel": {
      if (!b || !c) return false;
      const dy = c.y - projected(a, b, c.x);
      const xe = b.x >= a.x ? v.plotW : 0;
      const ye = projected(a, b, xe);
      return onLine([a, { x: xe, y: ye }]) || onLine([{ x: a.x, y: a.y + dy }, { x: xe, y: ye + dy }]);
    }
    case "fib_ext":
      return c !== undefined && x >= Math.min(a.x, c.x) - tol && x <= Math.max(a.x, c.x) + 120
        && fibExtPrices(d).some((f) => Math.abs(yOf(v, f.price) - y) <= tol);
    case "frvp": {
      const [p, q] = d.points;
      if (!b || !p || !q) return false;
      const profile = rangeProfile(v.bars, p.time, q.time);
      return profile.poc >= 0 && inBox({ x: a.x, y: yOf(v, profile.high) }, { x: b.x, y: yOf(v, profile.low) });
    }
    case "long_position":
    case "short_position":
      return b !== undefined && c !== undefined
        && inBox({ x: a.x, y: Math.min(a.y, b.y, c.y) }, { x: Math.max(a.x + 130, b.x, c.x), y: Math.max(a.y, b.y, c.y) });
    default:
      return b !== undefined && inBox(a, b);
  }
}

/** The topmost drawing under a press. */
export function drawingAt(drawings: readonly ChartDrawing[], v: DrawingGeometry, x: number, y: number): ChartDrawing | undefined {
  return [...drawings].reverse().find((d) => hitDrawing(d, v, x, y));
}

/** The drawing moved by whole candles and by price, every point together. */
export function moveDrawing(
  d: ChartDrawing,
  bars: readonly CandleBar[],
  barSeconds: number,
  byBars: number,
  priceOf: (price: number) => number,
): ChartDrawing {
  return {
    ...d,
    points: d.points.map((p) => {
      const at = bars.findIndex((b) => b.time >= p.time);
      const i = at < 0 ? bars.length - 1 : at;
      const to = bars[i]?.time === p.time ? bars[i + byBars] : undefined;
      return { time: to ? to.time : p.time + byBars * barSeconds, price: priceOf(p.price) };
    }),
  };
}
