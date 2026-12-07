// Footprint (cluster) bars: each bar split into what traded at each price.
// Modes: sold × bought, delta, volume, and imbalance (diagonal imbalances
// marked ▲/▼ with an outline, stacked imbalances as a labelled band). The
// point of control of each bar has a heavy outline.

import { ramp, withAlpha, type DirectionColours } from "../colour";
import type { BarFrame, MetaFrame } from "../frames";
import type { FootprintBar } from "../../wasm/orderflow";
import type { FootprintMode } from "../settings";
import { formatPrice, formatSize, lotsToSize } from "../words";
import type { Ctx } from "./surface";

export interface FootprintView {
  meta: MetaFrame;
  bars: readonly BarFrame[];
  /** From the shared study, same order as `bars`; null when not loaded. */
  analysis: readonly FootprintBar[] | null;
  mode: FootprintMode;
  offset: number;
  decimals: number;
  colours: DirectionColours;
}

const AXIS = 72;
const HEADER = 30;

function compact(lots: number, meta: MetaFrame): string {
  const v = lotsToSize(lots, meta);
  if (v === 0) return "0";
  if (v < 0.01) return "<0.01";
  return formatSize(lots, meta);
}

function rgba([r, g, b]: [number, number, number], a: number): string {
  return `rgba(${r},${g},${b},${a})`;
}

function hhmm(ms: number): string {
  const d = new Date(ms);
  return `${String(d.getUTCHours()).padStart(2, "0")}:${String(d.getUTCMinutes()).padStart(2, "0")}`;
}

/** Draw the newest bars that fit; returns how many were drawn. */
export function drawFootprint(ctx: Ctx, width: number, height: number, v: FootprintView): number {
  ctx.clearRect(0, 0, width, height);
  const c = v.colours;
  const colW = v.mode === "bidask" || v.mode === "imbalance" ? 104 : 72;
  const n = Math.max(0, Math.min(v.bars.length, Math.floor((width - AXIS) / colW)));
  if (!n) return 0;
  const first = v.bars.length - n;
  const bars = v.bars.slice(first);
  const tick = bars.at(-1)!.tick;
  let lo = Infinity, hi = -Infinity, maxVol = 1, maxAbs = 1;
  for (const b of bars) {
    for (const [p, buy, sell] of b.r) {
      lo = Math.min(lo, p); hi = Math.max(hi, p);
      maxVol = Math.max(maxVol, buy + sell); maxAbs = Math.max(maxAbs, Math.abs(buy - sell));
    }
  }
  if (lo > hi) return 0;
  const rows = Math.round((hi - lo) / tick) + 1;
  const plotH = height - HEADER;
  const rowH = Math.max(6, Math.min(18, plotH / rows));
  // Keep the newest close in view when the rows do not all fit.
  const lastClose = bars.at(-1)!.c ?? hi;
  const visibleRows = Math.floor(plotH / rowH);
  const topPrice = rows <= visibleRows ? hi : Math.min(hi, lastClose + Math.floor(visibleRows / 2) * tick);
  const yOf = (p: number) => HEADER + ((topPrice - p) / tick) * rowH;
  const text = rowH >= 11;
  const pd = 10 ** v.meta.pd;

  ctx.save();
  ctx.font = `${Math.min(12, Math.max(9, rowH - 3))}px system-ui, sans-serif`;
  ctx.textBaseline = "middle";
  // Price axis.
  ctx.fillStyle = c.muted;
  ctx.textAlign = "right";
  if (text) for (let p = topPrice; yOf(p) < height; p -= tick) ctx.fillText(formatPrice(p / pd + v.offset, v.decimals), AXIS - 6, yOf(p) + rowH / 2);

  bars.forEach((b, i) => {
    const x = AXIS + i * colW;
    const a = v.analysis?.[first + i] ?? null;
    const imb = new Map<number, -1 | 0 | 1>();
    if (a) for (const cell of a.cells) imb.set(cell[0], cell[3]);
    // Header: time and the bar's delta in words.
    const delta = b.b - b.s;
    ctx.fillStyle = c.text;
    ctx.textAlign = "center";
    ctx.fillText(hhmm(b.t), x + colW / 2, 8);
    ctx.fillStyle = delta >= 0 ? c.up : c.down;
    ctx.fillText(`${delta >= 0 ? "▲" : "▼"} Δ ${delta >= 0 ? "+" : "−"}${compact(Math.abs(delta), v.meta)}`, x + colW / 2, 21);
    for (const [p, buy, sell] of b.r) {
      const y = yOf(p);
      if (y + rowH < HEADER || y > height) continue;
      const vol = buy + sell, d = buy - sell;
      const mark = imb.get(p) ?? 0;
      if (v.mode === "delta") ctx.fillStyle = withAlpha(d >= 0 ? c.up : c.down, 0.15 + 0.6 * (Math.abs(d) / maxAbs));
      else ctx.fillStyle = rgba(ramp(vol / maxVol), 0.25 + 0.6 * (vol / maxVol));
      ctx.fillRect(x + 1, y, colW - 2, rowH - 1);
      if (v.mode === "imbalance" && mark !== 0) {
        ctx.strokeStyle = mark === 1 ? c.up : c.down;
        ctx.lineWidth = 2;
        ctx.strokeRect(x + 2, y + 1, colW - 4, rowH - 3);
      }
      if (!text) continue;
      ctx.fillStyle = c.text;
      ctx.textAlign = "center";
      let label: string;
      switch (v.mode) {
        case "delta": label = d === 0 ? "0" : `${d > 0 ? "+" : "−"}${compact(Math.abs(d), v.meta)}`; break;
        case "volume": label = compact(vol, v.meta); break;
        case "bidask": label = `${compact(sell, v.meta)} × ${compact(buy, v.meta)}`; break;
        case "imbalance": label = `${mark === -1 ? "▼" : ""}${compact(sell, v.meta)} × ${compact(buy, v.meta)}${mark === 1 ? "▲" : ""}`; break;
      }
      ctx.fillText(label, x + colW / 2, y + rowH / 2);
    }
    // Point of control: heavy outline.
    const poc = a?.poc ?? b.r.reduce<[number, number] | null>((m, [p, buy, sell]) => (!m || buy + sell > m[1] ? [p, buy + sell] : m), null)?.[0] ?? null;
    if (poc !== null) {
      ctx.strokeStyle = c.text;
      ctx.lineWidth = 2;
      ctx.strokeRect(x + 1, yOf(poc), colW - 2, rowH - 1);
    }
    // Stacked imbalances: a band on the side they favour, with words.
    if (v.mode === "imbalance" && a) {
      for (const s of a.stacks) {
        const yTop = yOf(s.high), yBot = yOf(s.low) + rowH;
        const left = s.side < 0;
        ctx.fillStyle = s.side > 0 ? c.up : c.down;
        ctx.fillRect(left ? x : x + colW - 4, yTop, 4, yBot - yTop);
        if (text) {
          ctx.textAlign = left ? "left" : "right";
          ctx.fillText(`${s.side > 0 ? "▲" : "▼"} stack ${s.levels}`, left ? x + 6 : x + colW - 6, yTop - 6);
        }
      }
    }
  });
  ctx.restore();
  return n;
}
