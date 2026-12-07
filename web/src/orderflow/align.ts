// Exchange or futures prices are not the broker's chart prices. Every view
// shifts order-flow prices by a live offset, chart mid − order-flow mid,
// averaged over the last minute (docs/ORDERFLOW.md, "Aligning to the chart").

import type { MetaFrame } from "./frames";

const MINUS = "−";

export interface AlignSample { at: number; offset: number }

/** A rolling average of chart mid − order-flow mid, in chart price units. */
export class Aligner {
  private readonly samples: AlignSample[] = [];

  constructor(readonly windowMs = 60_000, readonly minSamples = 5, readonly maxSamples = 600) {}

  /**
   * Add one pair of mids taken at the same moment. Both are chart prices
   * (the order-flow mid already divided by 10^pd). A pair more than 5% apart
   * is a wrong market, not an offset, and is refused.
   */
  add(at: number, chartMid: number, orderflowMid: number): boolean {
    if (!(chartMid > 0) || !(orderflowMid > 0) || !Number.isFinite(at)) return false;
    if (Math.abs(chartMid - orderflowMid) > orderflowMid * 0.05) return false;
    this.samples.push({ at, offset: chartMid - orderflowMid });
    if (this.samples.length > this.maxSamples) this.samples.splice(0, this.samples.length - this.maxSamples);
    return true;
  }

  private fresh(now: number): AlignSample[] {
    return this.samples.filter((s) => s.at > now - this.windowMs && s.at <= now + 5_000);
  }

  /** Enough recent samples to trade from. */
  ready(now: number): boolean {
    return this.fresh(now).length >= this.minSamples;
  }

  /** The averaged offset, or null with no recent sample. */
  offset(now: number): number | null {
    const s = this.fresh(now);
    if (!s.length) return null;
    return s.reduce((a, x) => a + x.offset, 0) / s.length;
  }

  clear(): void { this.samples.length = 0; }
}

/** An order-flow price integer as a plain price. */
export function ofPrice(p: number, meta: Pick<MetaFrame, "pd">): number {
  return p / 10 ** meta.pd;
}

/** An order-flow price integer on the user's chart. */
export function toChartPrice(p: number, meta: Pick<MetaFrame, "pd">, offset: number): number {
  return ofPrice(p, meta) + offset;
}

/** A chart price back to the order-flow integer nearest it. */
export function fromChartPrice(chart: number, meta: Pick<MetaFrame, "pd">, offset: number): number {
  return Math.round((chart - offset) * 10 ** meta.pd);
}

/** Round a broker price to the broker's tick, as a number with its digits. */
export function roundToTick(price: number, tickSize: number, digits: number): number {
  const step = tickSize > 0 ? tickSize : 10 ** -digits;
  const rounded = Math.round(price / step) * step;
  return Number(rounded.toFixed(Math.max(0, Math.min(12, digits))));
}

/**
 * The broker price for a ladder row: order-flow price plus the offset,
 * rounded to the broker's tick.
 */
export function ladderToBroker(p: number, meta: Pick<MetaFrame, "pd">, offset: number, spec: { tick_size: number; digits: number }): number {
  return roundToTick(toChartPrice(p, meta, offset), spec.tick_size, spec.digits);
}

/** "−$12.40", "+$3.10" or "$0.00", with a true minus. */
export function signedDollars(v: number): string {
  const cents = Math.round(v * 100);
  const body = `$${(Math.abs(cents) / 100).toLocaleString("en-GB", { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;
  return cents === 0 ? body : cents < 0 ? `${MINUS}${body}` : `+${body}`;
}

/** "−0.00215": an offset in the market's own price units, not money. */
function signedPoints(v: number, decimals: number): string {
  const body = Math.abs(v).toFixed(decimals);
  return Number(body) === 0 ? body : `${v < 0 ? MINUS : "+"}${body}`;
}

/** The label under the chart, worded per the data's source. */
export function alignmentLabel(source: string, offset: number | null, decimals = 2): string {
  if (offset === null) return "Not aligned yet: waiting for your chart's price";
  if (/gold/i.test(source)) return `${source}, aligned to spot by ${signedDollars(offset)}`;
  if (/futures order flow$/i.test(source)) return `${source}, aligned to your chart by ${signedPoints(offset, Math.max(1, decimals))}`;
  return `Aligned to your chart: ${signedDollars(offset)}`;
}
