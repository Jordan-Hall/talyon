// The liquidity heatmap. Each heat column is coloured once, into one pixel
// column of an offscreen canvas (one pixel per price cell), and the screen is
// drawn by stretching runs of those columns into place. A new second adds one
// column; nothing already coloured is coloured again unless history fills in
// behind it, the colour scale changes or the price moves off the grid.

import { buildLut, columnScale, IS_LITTLE_ENDIAN, type Scale } from "../colour";
import type { HeatFrame } from "../frames";
import type { OrderflowStore } from "../store";
import type { CanvasLike, Coords, Ctx, MakeCanvas } from "./surface";

export interface HeatOptions {
  /** A fixed colour scale in lots, or null for the frames' own. */
  fixed: Scale | null;
}

export class HeatLayer {
  private readonly lut = buildLut(IS_LITTLE_ENDIAN);
  private readonly grid: CanvasLike;
  private readonly gctx: Ctx;
  private readonly column: ImageData;
  private readonly pixels: Uint32Array;
  private readonly slotT: Float64Array;
  private readonly slotD: Float64Array;
  private head = 0;
  private count = 0;
  /** Price of the bottom row; null before the first column. */
  private base: number | null = null;
  private tick = 0;
  private lastT = -Infinity;
  private epoch = -1;
  private scaleKey = "";
  /** The store last synced: live and replay stores can share an epoch number. */
  private source: OrderflowStore | null = null;
  /** Columns coloured since the layer was made (for tests and the bench). */
  painted = 0;

  constructor(make: MakeCanvas, readonly capacity = 4096, readonly rows = 1600) {
    this.grid = make(capacity, rows);
    const g = this.grid.getContext("2d");
    if (!g) throw new Error("no 2d context for the heatmap");
    this.gctx = g;
    this.column = g.createImageData(1, rows);
    this.pixels = new Uint32Array(this.column.data.buffer);
    this.slotT = new Float64Array(capacity);
    this.slotD = new Float64Array(capacity);
  }

  /** Bring the offscreen columns up to date with the store. */
  sync(store: OrderflowStore, opts: HeatOptions): void {
    const key = opts.fixed ? `${opts.fixed.lo}:${opts.fixed.hi}` : "auto";
    const heat = store.heat;
    if (store !== this.source || store.heatEpoch !== this.epoch || key !== this.scaleKey) {
      this.source = store;
      this.epoch = store.heatEpoch;
      this.scaleKey = key;
      this.rebuild(heat, opts);
      return;
    }
    let i = heat.length;
    while (i > 0 && heat[i - 1]!.t > this.lastT) i--;
    for (; i < heat.length; i++) {
      if (!this.paint(heat[i]!, opts)) { this.rebuild(heat, opts); return; }
    }
  }

  private reset(): void {
    this.head = 0; this.count = 0; this.lastT = -Infinity;
    this.gctx.clearRect(0, 0, this.capacity, this.rows);
  }

  private rebuild(heat: readonly HeatFrame[], opts: HeatOptions): void {
    this.reset();
    const from = Math.max(0, heat.length - this.capacity);
    const newest = heat.at(-1);
    if (!newest) { this.base = null; return; }
    this.center(newest);
    for (let i = from; i < heat.length; i++) this.paint(heat[i]!, opts, true);
  }

  private center(h: HeatFrame): void {
    this.tick = h.tick;
    const mid = h.p0 + Math.floor(h.q.length / 2) * h.tick;
    this.base = mid - Math.floor(this.rows / 2) * h.tick;
  }

  /** Colour one column; false when it needs a new grid (other tick, off the grid). */
  private paint(h: HeatFrame, opts: HeatOptions, rebuilding = false): boolean {
    if (this.base === null) this.center(h);
    if (h.tick !== this.tick) return rebuilding ? true : false;
    const base = this.base!;
    const first = (h.p0 - base) / h.tick;
    const last = first + h.q.length - 1;
    // Rebase when the column's middle is off the grid; edges may clip.
    const middle = (first + last) / 2;
    if (!rebuilding && (middle < this.rows * 0.1 || middle > this.rows * 0.9)) return false;
    const { lo, hi } = columnScale(h, opts.fixed);
    const px = this.pixels, lut = this.lut, rows = this.rows;
    px.fill(0);
    // heatIndex, unrolled: 1 + round(254 * ln(q/lo) / ln(hi/lo)), clamped.
    const logLo = Math.log(lo), k = 254 / Math.log(hi / lo);
    for (let i = 0; i < h.q.length; i++) {
      const q = h.q[i]!;
      if (q <= 0) continue;
      const row = rows - 1 - (first + i);
      if (row < 0 || row >= rows) continue;
      px[row] = lut[q <= lo ? 1 : q >= hi ? 255 : 1 + Math.round((Math.log(q) - logLo) * k)]!;
    }
    const slot = this.head;
    this.gctx.putImageData(this.column, slot, 0);
    this.slotT[slot] = h.t;
    this.slotD[slot] = h.d;
    this.head = (this.head + 1) % this.capacity;
    this.count = Math.min(this.capacity, this.count + 1);
    this.lastT = Math.max(this.lastT, h.t);
    this.painted++;
    return true;
  }

  /**
   * Stretch the columns into place. `toChart` turns an order-flow price
   * integer into a chart price (with the alignment offset); `splitMs` breaks
   * runs at candle boundaries, where the chart's time axis may jump.
   */
  draw(ctx: Ctx, coords: Coords, toChart: (p: number) => number, splitMs: number): number {
    if (this.base === null || !this.count) return 0;
    const top = coords.priceToY(toChart(this.base + this.rows * this.tick));
    const bottom = coords.priceToY(toChart(this.base));
    if (top === null || bottom === null) return 0;
    const vis = coords.visible();
    ctx.imageSmoothingEnabled = false;
    let draws = 0;
    const start = (this.head - this.count + this.capacity) % this.capacity;
    let runStart = start, runLen = 0;
    const flush = () => {
      if (!runLen) return;
      const t0 = this.slotT[runStart]!;
      const endSlot = (runStart + runLen - 1) % this.capacity;
      const t1 = this.slotT[endSlot]! + this.slotD[endSlot]!;
      if (vis && (t1 < vis.from || t0 > vis.to)) return;
      const x0 = coords.timeToX(t0), x1 = coords.timeToX(t1);
      if (x0 === null || x1 === null || x1 <= x0 || x1 < 0 || x0 > coords.width) return;
      ctx.drawImage(this.grid, runStart, 0, runLen, this.rows, x0, top, x1 - x0, bottom - top);
      draws++;
    };
    for (let k = 0; k < this.count; k++) {
      const slot = (start + k) % this.capacity;
      if (runLen) {
        const prev = (slot - 1 + this.capacity) % this.capacity;
        const contiguous = slot !== 0
          && this.slotT[prev]! + this.slotD[prev]! === this.slotT[slot]!
          && this.slotD[prev] === this.slotD[slot]
          && (splitMs <= 0 || Math.floor(this.slotT[prev]! / splitMs) === Math.floor(this.slotT[slot]! / splitMs));
        if (!contiguous) { flush(); runStart = slot; runLen = 0; }
      } else runStart = slot;
      runLen++;
    }
    flush();
    return draws;
  }
}
