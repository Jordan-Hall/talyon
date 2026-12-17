/**
 * Pure OHLC Magnet Snap for chart drawings & crosshair precision.
 *
 * Mirrors institutional charting terminals:
 * - "off":    free pointer placement
 * - "weak":   snaps to nearest OHLC of the bar under the cursor when within `weakRadiusPx`
 * - "strong": always snaps to nearest OHLC of the bar under the cursor
 * Holding Ctrl/Meta temporarily toggles magnet (off -> weak, weak/strong -> off).
 */

import { priceToY, yToPrice, type CandleBar, type ScaleMode } from "./chart-math";

export type MagnetMode = "off" | "weak" | "strong";
export type OhlcField = "open" | "high" | "low" | "close";

export interface MagnetSnapResult {
  price: number;
  y: number;
  snapped: boolean;
  field: OhlcField | null;
  barIndex: number;
}

export function nextMagnetMode(mode: MagnetMode): MagnetMode {
  if (mode === "off") return "weak";
  if (mode === "weak") return "strong";
  return "off";
}

export function effectiveMagnetMode(mode: MagnetMode, modifierHeld: boolean): MagnetMode {
  if (!modifierHeld) return mode;
  return mode === "off" ? "weak" : "off";
}

export function snapToBarOhlc(input: {
  x: number;
  y: number;
  bars: readonly CandleBar[];
  indexOfX: (x: number) => number;
  minP: number;
  maxP: number;
  plotH: number;
  scaleMode: ScaleMode;
  mode: MagnetMode;
  weakRadiusPx?: number;
}): MagnetSnapResult {
  const { x, y, bars, indexOfX, minP, maxP, plotH, scaleMode, mode, weakRadiusPx = 24 } = input;
  const rawPrice = yToPrice(y, minP, maxP, plotH, scaleMode);
  const clampedIdx = bars.length > 0 ? Math.max(0, Math.min(bars.length - 1, Math.floor(indexOfX(x)))) : -1;

  if (mode === "off" || clampedIdx < 0) {
    return { price: rawPrice, y, snapped: false, field: null, barIndex: clampedIdx };
  }

  const bar = bars[clampedIdx];
  if (!bar) {
    return { price: rawPrice, y, snapped: false, field: null, barIndex: clampedIdx };
  }

  const candidates: readonly [OhlcField, number][] = [
    ["high", bar.high],
    ["low", bar.low],
    ["open", bar.open],
    ["close", bar.close],
  ];

  let bestField: OhlcField = "close";
  let bestPrice = bar.close;
  let bestY = priceToY(bar.close, minP, maxP, plotH, scaleMode);
  let bestDist = Infinity;

  for (const [field, price] of candidates) {
    const cy = priceToY(price, minP, maxP, plotH, scaleMode);
    const dist = Math.abs(cy - y);
    if (dist < bestDist) {
      bestDist = dist;
      bestField = field;
      bestPrice = price;
      bestY = cy;
    }
  }

  if (mode === "strong" || bestDist <= weakRadiusPx) {
    return { price: bestPrice, y: bestY, snapped: true, field: bestField, barIndex: clampedIdx };
  }

  return { price: rawPrice, y, snapped: false, field: null, barIndex: clampedIdx };
}
