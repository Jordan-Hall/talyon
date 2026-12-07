// What is drawn over the candles: volume bubbles, the best bid and ask, the
// detector marks and the developing point of control. Every colour has a
// second cue: buys are filled circles with ▲, sells are rings with ▼; the bid
// is a solid line and the ask a dashed one, each labelled; marks have their
// own shape and a word.

import { withAlpha, type DirectionColours } from "../colour";
import type { HeatFrame, MarkFrame, MarkKind, MetaFrame, TradesFrame } from "../frames";
import { indexAtOrAfter } from "../store";
import { formatPrice, formatSize, lotsToSize, MARK_LABEL, MARK_SHAPE, markWords, unitName } from "../words";
import type { Coords, Ctx } from "./surface";

export interface OverlayData {
  meta: MetaFrame;
  heat: readonly HeatFrame[];
  trades: readonly TradesFrame[];
  marks: readonly MarkFrame[];
  /** Developing point of control: [time ms, order-flow price]. */
  devPoc?: readonly [number, number][];
}

export interface OverlayOptions {
  colours: DirectionColours;
  offset: number;
  decimals: number;
  /** Coins (or contracts). */
  bubbleMin: number;
  largeLot: number;
  showMarks: Record<MarkKind, boolean>;
}

/** Something the pointer can hover for its words. */
export interface Hit { x: number; y: number; r: number; /** Built only when hovered. */ text: () => string }

function visibleSlice<T extends { t: number }>(items: readonly T[], coords: Coords, pad: number): [number, number] {
  const v = coords.visible();
  if (!v) return [0, items.length];
  return [Math.max(0, indexAtOrAfter(items, v.from - pad) - 1), Math.min(items.length, indexAtOrAfter(items, v.to + pad) + 1)];
}

export function bubbleRadius(size: number, largeLot: number): number {
  // Area grows with volume: a large lot is a 14 px circle.
  return Math.max(2.5, Math.min(40, 14 * Math.sqrt(size / Math.max(1e-9, largeLot))));
}

export function drawOverlay(ctx: Ctx, coords: Coords, d: OverlayData, o: OverlayOptions): Hit[] {
  const hits: Hit[] = [];
  const pd = 10 ** d.meta.pd;
  const y = (p: number) => coords.priceToY(p / pd + o.offset);
  const c = o.colours;
  const unit = unitName(d.meta.sym);
  const price = (p: number) => formatPrice(p / pd + o.offset, o.decimals);

  // Best bid and ask, step lines through the heat columns.
  const [h0, h1] = visibleSlice(d.heat, coords, 2000);
  for (const side of ["bid", "ask"] as const) {
    ctx.save();
    ctx.beginPath();
    ctx.strokeStyle = side === "bid" ? c.up : c.down;
    ctx.lineWidth = 1.5;
    ctx.setLineDash(side === "bid" ? [] : [5, 4]);
    let started = false;
    let lastY = 0, lastX = 0;
    for (let i = h0; i < h1; i++) {
      const h = d.heat[i]!;
      const p = side === "bid" ? h.bb : h.ba;
      const x0 = coords.timeToX(h.t), x1 = coords.timeToX(h.t + h.d);
      if (p <= 0 || x0 === null || x1 === null) { started = false; continue; }
      const yy = y(p);
      if (yy === null) { started = false; continue; }
      if (!started) { ctx.moveTo(x0, yy); started = true; } else ctx.lineTo(x0, yy);
      ctx.lineTo(x1, yy);
      lastX = x1; lastY = yy;
    }
    ctx.stroke();
    const newest = d.heat[h1 - 1];
    if (newest && started) {
      const p = side === "bid" ? newest.bb : newest.ba;
      ctx.setLineDash([]);
      ctx.font = "11px system-ui, sans-serif";
      ctx.textAlign = "right";
      ctx.textBaseline = side === "bid" ? "top" : "bottom";
      ctx.fillStyle = c.text;
      ctx.fillText(`${side === "bid" ? "Best bid" : "Best ask"} ${price(p)}`, Math.min(lastX, coords.width) - 4, lastY + (side === "bid" ? 3 : -3));
    }
    ctx.restore();
  }

  // Volume bubbles.
  const [t0, t1] = visibleSlice(d.trades, coords, 2000);
  ctx.save();
  ctx.font = "bold 10px system-ui, sans-serif";
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  const upFill = withAlpha(c.up, 0.55);
  for (let i = t0; i < t1; i++) {
    const f = d.trades[i]!;
    const x = coords.timeToX(f.t + f.d / 2);
    if (x === null || x < -40 || x > coords.width + 40) continue;
    for (let j = 0; j < f.r.length; j += 3) {
      const buy = f.r[j + 1]!, sell = f.r[j + 2]!;
      const size = lotsToSize(buy + sell, d.meta);
      if (size < o.bubbleMin || size <= 0) continue;
      const yy = y(f.r[j]!);
      if (yy === null) continue;
      const r = bubbleRadius(size, o.largeLot);
      const buying = buy >= sell;
      ctx.beginPath();
      ctx.arc(x, yy, r, 0, Math.PI * 2);
      if (buying) {
        ctx.fillStyle = upFill;
        ctx.fill();
        ctx.strokeStyle = c.up;
        ctx.lineWidth = 1;
        ctx.stroke();
      } else {
        ctx.strokeStyle = c.down;
        ctx.lineWidth = Math.max(1.5, Math.min(4, r / 4));
        ctx.stroke();
      }
      if (r >= 7) {
        ctx.fillStyle = buying ? c.text : c.down;
        ctx.fillText(buying ? "▲" : "▼", x, yy);
      }
      const px = f.r[j]!;
      hits.push({ x, y: yy, r, text: () => `${buying ? "▲ Mostly bought" : "▼ Mostly sold"}: ${formatSize(buy, d.meta)} bought, ${formatSize(sell, d.meta)} sold ${unit} at ${price(px)}` });
    }
  }
  ctx.restore();

  // Developing point of control.
  if (d.devPoc && d.devPoc.length > 1) {
    ctx.save();
    ctx.beginPath();
    ctx.setLineDash([2, 3]);
    ctx.strokeStyle = c.text;
    ctx.lineWidth = 1;
    let started = false;
    for (const [t, p] of d.devPoc) {
      const x = coords.timeToX(t), yy = y(p);
      if (x === null || yy === null) continue;
      if (!started) { ctx.moveTo(x, yy); started = true; } else ctx.lineTo(x, yy);
    }
    ctx.stroke();
    ctx.restore();
  }

  // Marks.
  const [m0, m1] = visibleSlice(d.marks, coords, 0);
  ctx.save();
  ctx.font = "11px system-ui, sans-serif";
  ctx.textAlign = "left";
  ctx.textBaseline = "middle";
  for (let i = m0; i < m1; i++) {
    const m = d.marks[i]!;
    if (!o.showMarks[m.what]) continue;
    const x = coords.timeToX(m.t), yy = y(m.p);
    if (x === null || yy === null || x < -10 || x > coords.width + 10) continue;
    const colour = m.a === 1 ? c.up : m.a === -1 ? c.down : c.text;
    drawMarkShape(ctx, MARK_SHAPE[m.what], x, yy, 7, colour, m.a);
    ctx.fillStyle = c.text;
    ctx.fillText(MARK_LABEL[m.what], x + 10, yy);
    hits.push({ x, y: yy, r: 9, text: () => markWords(m, { meta: d.meta, offset: o.offset, decimals: o.decimals }) });
  }
  ctx.restore();
  return hits;
}

export function drawMarkShape(ctx: Ctx, shape: (typeof MARK_SHAPE)[MarkKind], x: number, y: number, s: number, colour: string, dir: -1 | 0 | 1): void {
  ctx.save();
  ctx.fillStyle = colour;
  ctx.strokeStyle = colour;
  ctx.lineWidth = 2;
  ctx.setLineDash([]);
  ctx.beginPath();
  // Chevrons point up for buying, down for selling.
  const d = dir === -1 ? -1 : 1;
  switch (shape) {
    case "square":
      ctx.rect(x - s * 0.8, y - s * 0.8, s * 1.6, s * 1.6);
      ctx.fill();
      break;
    case "chevrons":
      for (const cy of [y - s * 0.4, y + s * 0.4]) {
        ctx.moveTo(x - s, cy + (d * s) / 2);
        ctx.lineTo(x, cy - (d * s) / 2);
        ctx.lineTo(x + s, cy + (d * s) / 2);
      }
      ctx.stroke();
      break;
    case "bolt":
      ctx.moveTo(x + s * 0.3, y - s);
      ctx.lineTo(x - s * 0.5, y + s * 0.1);
      ctx.lineTo(x + s * 0.2, y + s * 0.1);
      ctx.lineTo(x - s * 0.3, y + s);
      ctx.stroke();
      break;
    case "diamond":
      ctx.moveTo(x, y - s);
      ctx.lineTo(x + s, y);
      ctx.lineTo(x, y + s);
      ctx.lineTo(x - s, y);
      ctx.closePath();
      ctx.fill();
      break;
    case "bar":
      ctx.rect(x - s * 0.35, y - s, s * 0.7, s * 2);
      ctx.fill();
      break;
    case "cross":
      ctx.moveTo(x - s * 0.7, y - s * 0.7);
      ctx.lineTo(x + s * 0.7, y + s * 0.7);
      ctx.moveTo(x + s * 0.7, y - s * 0.7);
      ctx.lineTo(x - s * 0.7, y + s * 0.7);
      ctx.stroke();
      break;
  }
  ctx.restore();
}

/** The nearest hit within its radius (plus a little), for tooltips. */
export function hitAt(hits: readonly Hit[], x: number, y: number): Hit | null {
  let best: Hit | null = null, bestD = Infinity;
  for (const h of hits) {
    const d = Math.hypot(h.x - x, h.y - y);
    if (d <= h.r + 4 && d < bestD) { best = h; bestD = d; }
  }
  return best;
}
