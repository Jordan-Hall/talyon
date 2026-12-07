// A second market laid over the chart: both start level at the left edge of
// what is on screen, so the gap between them is how much further one has moved.

import type { CandleBar } from "./chart-math";

export interface CompareLine {
  /** One per bar of the chart, in the chart's own prices; null where the other market has none. */
  values: (number | null)[];
  /** The other market's move since the left edge, in percent, per bar. */
  percents: (number | null)[];
}

export function compareLine(bars: readonly CandleBar[], other: readonly CandleBar[], from: number): CompareLine {
  let j = -1;
  const closes = bars.map((b) => {
    while (j + 1 < other.length && other[j + 1]!.time <= b.time) j++;
    return other[j]?.close ?? null;
  });
  const start = closes.findIndex((c, i) => i >= from && c !== null);
  const base = closes[start] ?? 0;
  const level = bars[start]?.close ?? 0;
  if (base <= 0 || level <= 0) {
    return { values: closes.map(() => null), percents: closes.map(() => null) };
  }
  return {
    values: closes.map((c) => (c === null ? null : (level * c) / base)),
    percents: closes.map((c) => (c === null ? null : (c / base - 1) * 100)),
  };
}
