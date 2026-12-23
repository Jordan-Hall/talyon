// Draws the engine's studies, the same way as the phone (ChartCanvas.kt):
// what each line is comes from its role in the catalogue.
import { withAlpha, type ChartColours } from "./chartColours";
import type { DrawnStudy } from "./studies";

export interface StudyPlot {
  from: number;
  to: number;
  /** The candle whose value is read out, when it is not the last one drawn. */
  latest?: number;
  width: number;
  barW: number;
  x: (index: number) => number;
  xTime: (time: number) => number;
}

const FONT = "10px ui-monospace, SFMono-Regular, Menlo, monospace";
const at = (s: DrawnStudy, line: number, i: number): number | null => {
  const v = s.lines[line]?.values[i];
  return typeof v === "number" && Number.isFinite(v) ? v : null;
};
const roleOf = (s: DrawnStudy, line: number) => s.roles[line] ?? "main";

function lineColour(role: string, c: ChartColours): string {
  switch (role) {
    case "upper":
    case "cloud_a":
      return withAlpha(c.up, 0.72);
    case "lower":
    case "cloud_b":
      return withAlpha(c.down, 0.72);
    case "middle":
      return withAlpha(c.lastPrice, 0.8);
    case "signal":
      return c.series.macdSignal;
    default:
      return c.series.bollinger;
  }
}

function path(ctx: CanvasRenderingContext2D, s: DrawnStudy, n: number, p: StudyPlot, y: (v: number) => number) {
  ctx.beginPath();
  let started = false;
  for (let i = p.from; i <= p.to; i++) {
    const v = at(s, n, i);
    if (v === null) {
      started = false;
      continue;
    }
    if (started) ctx.lineTo(p.x(i), y(v));
    else ctx.moveTo(p.x(i), y(v));
    started = true;
  }
  ctx.stroke();
}

/** Studies that belong on the candles. */
export function drawPriceStudy(ctx: CanvasRenderingContext2D, s: DrawnStudy, p: StudyPlot, y: (price: number) => number, c: ChartColours) {
  ctx.save();
  ctx.setLineDash([]);
  for (const b of s.boxes) {
    const x1 = Math.max(0, p.xTime(b.start_time));
    const x2 = Math.min(p.width, p.xTime(b.end_time));
    if (x2 <= x1 + 1) continue;
    const [top, bottom] = [y(b.high), y(b.low)];
    const tint = /london/i.test(b.name) ? c.series.bollinger : /ny|new york/i.test(b.name) ? c.series.ema50 : c.series.rsi;
    ctx.fillStyle = withAlpha(tint, 0.08);
    ctx.fillRect(x1, top, x2 - x1, Math.max(2, bottom - top));
    ctx.strokeStyle = withAlpha(tint, 0.45);
    ctx.lineWidth = 1;
    for (const edge of [top, bottom]) {
      ctx.beginPath();
      ctx.moveTo(x1, edge);
      ctx.lineTo(x2, edge);
      ctx.stroke();
    }
    ctx.fillStyle = withAlpha(tint, 0.8);
    ctx.font = FONT;
    ctx.fillText(b.name, x1 + 4, top + 12);
  }
  const [a, b] = [s.roles.indexOf("cloud_a"), s.roles.indexOf("cloud_b")];
  if (a >= 0 && b >= 0) {
    for (let i = p.from; i < p.to; i++) {
      const [a0, b0, a1, b1] = [at(s, a, i), at(s, b, i), at(s, a, i + 1), at(s, b, i + 1)];
      if (a0 === null || b0 === null || a1 === null || b1 === null) continue;
      ctx.fillStyle = withAlpha(a0 >= b0 ? c.up : c.down, 0.12);
      ctx.beginPath();
      ctx.moveTo(p.x(i), y(a0));
      ctx.lineTo(p.x(i + 1), y(a1));
      ctx.lineTo(p.x(i + 1), y(b1));
      ctx.lineTo(p.x(i), y(b0));
      ctx.closePath();
      ctx.fill();
    }
  }
  const side = (i: number) => (s.flags[i] !== false ? c.up : c.down);
  s.lines.forEach((_, n) => {
    const role = roleOf(s, n);
    if (role === "trend") {
      ctx.lineWidth = 1.8;
      for (let i = p.from; i < p.to; i++) {
        const [v0, v1] = [at(s, n, i), at(s, n, i + 1)];
        if (v0 === null || v1 === null || s.flags[i] !== s.flags[i + 1]) continue;
        ctx.strokeStyle = side(i);
        ctx.beginPath();
        ctx.moveTo(p.x(i), y(v0));
        ctx.lineTo(p.x(i + 1), y(v1));
        ctx.stroke();
      }
    } else if (role === "dots" || role === "mark_up" || role === "mark_down") {
      for (let i = p.from; i <= p.to; i++) {
        const v = at(s, n, i);
        if (v === null) continue;
        ctx.beginPath();
        if (role === "dots") {
          ctx.fillStyle = side(i);
          ctx.arc(p.x(i), y(v), 1.8, 0, Math.PI * 2);
        } else {
          // Outside the candle and pointing at it.
          const d = role === "mark_up" ? 1 : -1;
          ctx.fillStyle = d > 0 ? c.up : c.down;
          const tip = y(v) + d * 6;
          ctx.moveTo(p.x(i), tip);
          ctx.lineTo(p.x(i) - 5, tip + d * 8);
          ctx.lineTo(p.x(i) + 5, tip + d * 8);
          ctx.closePath();
        }
        ctx.fill();
      }
    } else {
      ctx.strokeStyle = lineColour(role, c);
      ctx.lineWidth = role === "middle" ? 1.1 : 1.4;
      path(ctx, s, n, p, y);
    }
  });
  ctx.restore();
}

/** The pane's fixed scale, or what is on screen with the levels that belong to it. Null when there is nothing to draw. */
export function paneScale(s: DrawnStudy, from: number, to: number): [number, number] | null {
  let lo = Infinity;
  let hi = -Infinity;
  for (let n = 0; n < s.lines.length; n++) {
    for (let i = from; i <= to; i++) {
      const v = at(s, n, i);
      if (v === null) continue;
      lo = Math.min(lo, v);
      hi = Math.max(hi, v);
    }
  }
  if (lo > hi) return null;
  if (s.range && s.range[1] > s.range[0]) return s.range;
  for (const v of s.roles.includes("histogram") ? [0, ...s.levels] : s.levels) {
    lo = Math.min(lo, v);
    hi = Math.max(hi, v);
  }
  if (hi > lo) return [lo, hi];
  const pad = lo === 0 ? 1 : Math.abs(lo) * 0.01;
  return [lo - pad, hi + pad];
}

export const paneName = (s: DrawnStudy) => (s.name || s.key) + (s.key === "cvd" ? ", estimated from candles" : s.volume ? ", tick volume" : "");

/** Enough figures to read whether the value is 1.0842 or 54,000. */
export function studyValue(v: number): string {
  const size = Math.abs(v);
  if (size >= 1000) return Math.round(v).toLocaleString("en-GB");
  return v.toFixed(size >= 10 ? 1 : size >= 0.1 ? 2 : size === 0 ? 0 : 5);
}

/** Where a lower study is drawn: a pane under the candles, or a box on them. */
export interface PaneRect {
  x: number;
  y: number;
  w: number;
  h: number;
  /** On the candles, so its figures go inside and the candles show faintly through. */
  boxed: boolean;
}

/** The background and top edge of a lower study. */
export function drawPaneBack(ctx: CanvasRenderingContext2D, r: PaneRect, axisW: number, c: ChartColours) {
  ctx.fillStyle = r.boxed ? withAlpha(c.background, 0.88) : c.axisBackground;
  ctx.fillRect(r.x, r.y, r.w, r.h);
  ctx.strokeStyle = c.grid;
  ctx.lineWidth = 1;
  if (r.boxed) {
    ctx.strokeRect(r.x + 0.5, r.y + 0.5, r.w - 1, r.h - 1);
    return;
  }
  ctx.beginPath();
  ctx.moveTo(r.x, r.y);
  ctx.lineTo(r.x + r.w + axisW, r.y);
  ctx.stroke();
}

/** A level's figure: on the price axis for a pane, just inside the left edge for a box, clear of its name. */
export function drawPaneFigure(ctx: CanvasRenderingContext2D, r: PaneRect, label: string, y: number) {
  ctx.fillText(label, r.boxed ? r.x + 5 : r.x + r.w + 5, y);
}

/** A study in a pane of its own, or in a box on the chart. `p` covers the candles inside it. */
export function drawPaneStudy(ctx: CanvasRenderingContext2D, s: DrawnStudy, p: StudyPlot, r: PaneRect, axisW: number, c: ChartColours) {
  const { x: left, y: top, w: across, h: height } = r;
  const scale = paneScale(s, p.from, p.to);
  ctx.save();
  ctx.setLineDash([]);
  drawPaneBack(ctx, r, axisW, c);
  ctx.font = FONT;
  if (!scale) {
    const any = s.lines.some((l) => l.values.some((v) => typeof v === "number"));
    ctx.fillStyle = c.axisText;
    ctx.fillText(`${paneName(s)}: ${any ? "nothing on this part of the chart" : s.volume ? "none from this market" : "needs more candles"}`, left + 6, top + 12);
    ctx.restore();
    return;
  }
  const [lo, hi] = scale;
  const y = (v: number) => top + 16 + ((hi - v) / (hi - lo)) * (height - 22);
  ctx.save();
  ctx.beginPath();
  ctx.rect(left, top, across, height);
  ctx.clip();
  ctx.strokeStyle = withAlpha(c.series.neutral, 0.35);
  ctx.setLineDash([3, 4]);
  for (const level of s.levels) {
    if (level < lo || level > hi) continue;
    ctx.beginPath();
    ctx.moveTo(left, y(level));
    ctx.lineTo(left + across, y(level));
    ctx.stroke();
  }
  ctx.setLineDash([]);
  s.lines.forEach((_, n) => {
    const role = roleOf(s, n);
    if (role === "histogram") {
      const w = Math.max(1.5, p.barW * 0.56);
      for (let i = p.from; i <= p.to; i++) {
        const v = at(s, n, i);
        if (v === null) continue;
        ctx.fillStyle = withAlpha(v >= 0 ? c.up : c.down, 0.6);
        ctx.fillRect(p.x(i) - w / 2, Math.min(y(v), y(0)), w, Math.max(1, Math.abs(y(v) - y(0))));
      }
    } else {
      ctx.strokeStyle = lineColour(role, c);
      ctx.lineWidth = role === "signal" ? 1.2 : 1.5;
      path(ctx, s, n, p, y);
    }
  });
  ctx.restore();
  let last: number | null = null;
  for (let i = p.latest ?? p.to; i >= 0 && last === null; i--) last = at(s, 0, i);
  ctx.fillStyle = c.text;
  ctx.fillText(`${paneName(s)} ${last === null ? "" : studyValue(last)}`.trim(), left + 6, top + 12);
  ctx.fillStyle = c.axisText;
  for (const v of s.levels.length > 0 ? s.levels : [hi, lo]) {
    if (v >= lo && v <= hi) drawPaneFigure(ctx, r, studyValue(v), y(v) + 3);
  }
  ctx.restore();
}

/** How many panes fit under the candles, and how tall each is. The candles keep at least 160 px, except that one pane always shows. */
export function panes(wanted: number, height: number, timeH: number): { count: number; each: number } {
  if (wanted <= 0) return { count: 0, each: 0 };
  const best = Math.min(120, Math.max(78, Math.round(height * 0.22)));
  const room = height - timeH - 160;
  const count = Math.max(1, Math.min(wanted, Math.floor(room / 48)));
  return { count, each: count === 1 ? best : Math.min(best, Math.floor(room / count)) };
}
