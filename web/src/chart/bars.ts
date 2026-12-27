// Price history for charts. The chart asks a BarSource, so it does not care
// where bars come from; the site's source is the hub (`GET /v1/market/bars`,
// the brand's desk's own broker bars).

import type { Bar } from "../api/types";

/** The app's timeframes (android ChartScreen.kt TIMEFRAMES), with their length. */
export const TIMEFRAMES = [
  { id: "M1", label: "1 min", seconds: 60 },
  { id: "M5", label: "5 min", seconds: 300 },
  { id: "M15", label: "15 min", seconds: 900 },
  { id: "M30", label: "30 min", seconds: 1800 },
  { id: "H1", label: "1 hour", seconds: 3600 },
  { id: "H4", label: "4 hours", seconds: 14400 },
  { id: "D1", label: "1 day", seconds: 86400 },
] as const;

export type Timeframe = (typeof TIMEFRAMES)[number]["id"];

export function isTimeframe(s: string): s is Timeframe {
  return TIMEFRAMES.some((t) => t.id === s);
}

export interface BarSource {
  /** The latest `count` bars, oldest first. */
  bars(symbol: string, timeframe: Timeframe, count: number): Promise<Bar[]>;
}

/** Bars ready to draw: whole seconds, oldest first, one per time, sane prices. */
export function cleanBars(bars: readonly Bar[]): Bar[] {
  const byTime = new Map<number, Bar>();
  for (const b of bars) {
    const time = Math.floor(b.time);
    const prices = [b.open, b.high, b.low, b.close];
    if (time <= 0 || prices.some((p) => !Number.isFinite(p) || p <= 0)) continue;
    const high = Math.max(...prices);
    const low = Math.min(...prices);
    byTime.set(time, { time, open: b.open, high, low, close: b.close, ...(b.volume === undefined ? {} : { volume: b.volume }) });
  }
  return [...byTime.values()].sort((a, b) => a.time - b.time);
}
