// The pane under the chart: delta per bar as a histogram (above the zero line
// is net buying, below is net selling), the session's cumulative delta as a
// line with its value in words, and the resting bid/ask imbalance near the
// mid (bids heavier above the line, offers heavier below).

import type { DirectionColours } from "../colour";
import type { BarFrame, HeatFrame, MetaFrame } from "../frames";
import { indexAtOrAfter } from "../store";
import { signedSize, unitName } from "../words";
import type { Coords, Ctx } from "./surface";

export interface CvdData { meta: MetaFrame; bars: readonly BarFrame[]; heat: readonly HeatFrame[] }

/** Bid share minus ask share within $50 of the mid: −1 to 1, 0 when empty. */
export function imbalance(h: Pick<HeatFrame, "bd" | "ad">): number {
  const total = h.bd + h.ad;
  return total > 0 ? (h.bd - h.ad) / total : 0;
}

export function drawCvd(ctx: Ctx, coords: Coords, width: number, height: number, d: CvdData, c: DirectionColours): { cvd: number | null } {
  ctx.clearRect(0, 0, width, height);
  const deltaH = Math.round(height * 0.68);
  const imbTop = deltaH + 6, imbH = height - imbTop - 2;
  const v = coords.visible();
  const b0 = v ? Math.max(0, indexAtOrAfter(d.bars, v.from - 3_600_000) - 1) : 0;
  const b1 = v ? Math.min(d.bars.length, indexAtOrAfter(d.bars, v.to) + 1) : d.bars.length;
  let maxDelta = 1, cvdLo = Infinity, cvdHi = -Infinity;
  for (let i = b0; i < b1; i++) {
    const b = d.bars[i]!;
    maxDelta = Math.max(maxDelta, Math.abs(b.b - b.s));
    cvdLo = Math.min(cvdLo, b.cvd); cvdHi = Math.max(cvdHi, b.cvd);
  }
  const zero = deltaH / 2;
  ctx.save();
  ctx.strokeStyle = c.grid;
  ctx.lineWidth = 1;
  ctx.setLineDash([]);
  ctx.beginPath();
  ctx.moveTo(0, zero); ctx.lineTo(width, zero);
  ctx.moveTo(0, imbTop + imbH / 2); ctx.lineTo(width, imbTop + imbH / 2);
  ctx.stroke();

  // Delta histogram.
  for (let i = b0; i < b1; i++) {
    const b = d.bars[i]!;
    const x0 = coords.timeToX(b.t), x1 = coords.timeToX(b.t + b.d);
    if (x0 === null || x1 === null || x1 < 0 || x0 > width) continue;
    const delta = b.b - b.s;
    const h = (Math.abs(delta) / maxDelta) * (deltaH / 2 - 2);
    const w = Math.max(1, (x1 - x0) * 0.7);
    ctx.fillStyle = delta >= 0 ? c.up : c.down;
    ctx.fillRect((x0 + x1) / 2 - w / 2, delta >= 0 ? zero - h : zero, w, h);
  }

  // Cumulative delta line.
  let last: number | null = null;
  if (cvdHi >= cvdLo) {
    const span = cvdHi - cvdLo || 1;
    const yOf = (x: number) => 4 + ((cvdHi - x) / span) * (deltaH - 8);
    ctx.beginPath();
    ctx.strokeStyle = c.text;
    ctx.lineWidth = 1.5;
    let started = false;
    for (let i = b0; i < b1; i++) {
      const b = d.bars[i]!;
      const x = coords.timeToX(b.t + b.d / 2);
      if (x === null) continue;
      if (!started) { ctx.moveTo(x, yOf(b.cvd)); started = true; } else ctx.lineTo(x, yOf(b.cvd));
      last = b.cvd;
    }
    ctx.stroke();
  }

  // Resting imbalance near the mid.
  const h0 = v ? Math.max(0, indexAtOrAfter(d.heat, v.from) - 1) : 0;
  const h1 = v ? Math.min(d.heat.length, indexAtOrAfter(d.heat, v.to) + 1) : d.heat.length;
  ctx.beginPath();
  ctx.strokeStyle = c.muted;
  ctx.lineWidth = 1;
  let started = false;
  for (let i = h0; i < h1; i++) {
    const h = d.heat[i]!;
    const x = coords.timeToX(h.t + h.d / 2);
    if (x === null) continue;
    const yy = imbTop + imbH / 2 - (imbalance(h) * imbH) / 2;
    if (!started) { ctx.moveTo(x, yy); started = true; } else ctx.lineTo(x, yy);
  }
  ctx.stroke();

  ctx.font = "11px system-ui, sans-serif";
  ctx.fillStyle = c.muted;
  ctx.textAlign = "left";
  ctx.textBaseline = "top";
  ctx.fillText("Delta per bar ▲ bought / ▼ sold", 4, 2);
  ctx.fillText("▲ Bids heavier", 4, imbTop);
  ctx.textBaseline = "bottom";
  ctx.fillText("▼ Offers heavier", 4, height - 1);
  if (last !== null) {
    ctx.textAlign = "right";
    ctx.textBaseline = "top";
    ctx.fillStyle = c.text;
    ctx.fillText(`Cumulative delta ${signedSize(last, d.meta)} ${unitName(d.meta.sym)}`, width - 4, 2);
  }
  ctx.restore();
  return { cvd: last };
}
