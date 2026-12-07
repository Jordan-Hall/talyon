// Screen positions from KedgeChart, so the heatmap and bubbles line up with
// its candles. Times go through the chart's logical (bar index) axis: a candle
// at index i covers i − 0.5 to i + 0.5, so a time inside a candle lands
// proportionally inside it, and times past the last candle continue at the
// candle length.

import type { KedgeCandleSeries, KedgeChart } from "../../chart/kedge-chart";
import type { Coords } from "./surface";

/** `starts` are candle start times in ms, ascending; `barMs` the candle length. */
export function chartCoords(
  chart: KedgeChart,
  series: KedgeCandleSeries,
  starts: readonly number[],
  barMs: number,
  width: number,
  height: number,
): Coords {
  const ts = chart.timeScale();
  const logicalOf = (ms: number): number | null => {
    if (!starts.length) return null;
    let lo = 0, hi = starts.length - 1;
    if (ms < starts[0]!) return (ms - starts[0]!) / barMs - 0.5;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (starts[mid]! <= ms) lo = mid;
      else hi = mid - 1;
    }
    const frac = (ms - starts[lo]!) / barMs;
    return lo - 0.5 + (lo < starts.length - 1 ? Math.min(1, frac) : frac);
  };
  const timeOf = (logical: number): number => {
    if (!starts.length) return 0;
    const i = Math.floor(logical + 0.5);
    const base = i < 0 ? starts[0]! + i * barMs : i >= starts.length ? starts.at(-1)! + (i - starts.length + 1) * barMs : starts[i]!;
    return base + (logical + 0.5 - i) * barMs;
  };
  return {
    width,
    height,
    timeToX: (ms) => {
      const l = logicalOf(ms);
      return l === null ? null : ts.logicalToCoordinate(l);
    },
    priceToY: (p) => series.priceToCoordinate(p),
    yToPrice: (y) => series.coordinateToPrice(y),
    visible: () => {
      const r = ts.getVisibleLogicalRange();
      return r ? { from: timeOf(r.from), to: timeOf(r.to) } : null;
    },
    key: () => {
      const r = ts.getVisibleLogicalRange();
      return `${r?.from}:${r?.to}:${width}:${height}:${series.priceToCoordinate(0)}:${series.priceToCoordinate(1e5)}:${starts.length}`;
    },
  };
}
