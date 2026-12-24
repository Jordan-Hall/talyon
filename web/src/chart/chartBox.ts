// Where a study sits on the chart, as fractions of the plot, so it keeps its
// place when the window or phone turns.

export interface ChartBox {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** What is held: the whole box, or the edges named by compass point. */
export type BoxGrip = "move" | "n" | "s" | "e" | "w" | "ne" | "nw" | "se" | "sw";

/** The strip along the bottom that volume has always had. */
export const VOLUME_BOX: ChartBox = { x: 0, y: 0.82, w: 1, h: 0.18 };

export const MIN_BOX_W = 70;
export const MIN_BOX_H = 40;
const SNAP = 0.02;

const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));
const round = (v: number) => Math.round(v * 1e4) / 1e4;

/** A box from saved settings, or null when it is not one that fits on a chart. */
export function parseBox(raw: unknown): ChartBox | null {
  if (!raw || typeof raw !== "object") return null;
  const { x, y, w, h } = raw as Record<string, unknown>;
  if (![x, y, w, h].every((v) => typeof v === "number" && Number.isFinite(v))) return null;
  const b = { x, y, w, h } as ChartBox;
  if (b.w <= 0 || b.h <= 0 || b.x < 0 || b.y < 0 || b.x + b.w > 1.001 || b.y + b.h > 1.001) return null;
  return b;
}

/** Boxes from saved settings, by study. One that does not fit is left out. */
export function parseStudyBoxes(raw: unknown): Record<string, ChartBox> {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return {};
  const out: Record<string, ChartBox> = {};
  for (const [key, value] of Object.entries(raw)) {
    const box = /^\w+$/.test(key) ? parseBox(value) : null;
    if (box) out[key] = box;
  }
  return out;
}

/** Where a study lands when it leaves its own pane, clear of `others` already placed. */
export function firstBox(others: number): ChartBox {
  return { x: 0.3, y: round(0.06 + (others % 4) * 0.18), w: 0.68, h: 0.24 };
}

/** `box` after dragging `grip` by a number of pixels. It never leaves the plot. */
export function dragBox(box: ChartBox, grip: BoxGrip, dx: number, dy: number, plotW: number, plotH: number): ChartBox {
  const fx = dx / plotW;
  const fy = dy / plotH;
  if (grip === "move") {
    let x = clamp(box.x + fx, 0, 1 - box.w);
    let y = clamp(box.y + fy, 0, 1 - box.h);
    if (x < SNAP) x = 0;
    if (x + box.w > 1 - SNAP) x = 1 - box.w;
    if (y < SNAP) y = 0;
    if (y + box.h > 1 - SNAP) y = 1 - box.h;
    return { x: round(x), y: round(y), w: box.w, h: box.h };
  }
  const minW = Math.min(1, MIN_BOX_W / plotW);
  const minH = Math.min(1, MIN_BOX_H / plotH);
  let left = box.x;
  let right = box.x + box.w;
  let top = box.y;
  let bottom = box.y + box.h;
  const near = (v: number) => (v < SNAP ? 0 : v > 1 - SNAP ? 1 : v);
  if (grip.includes("w")) left = clamp(near(left + fx), 0, Math.max(0, right - minW));
  if (grip.includes("e")) right = clamp(near(right + fx), Math.min(1, left + minW), 1);
  if (grip.includes("n")) top = clamp(near(top + fy), 0, Math.max(0, bottom - minH));
  if (grip.includes("s")) bottom = clamp(near(bottom + fy), Math.min(1, top + minH), 1);
  return { x: round(left), y: round(top), w: round(right - left), h: round(bottom - top) };
}
