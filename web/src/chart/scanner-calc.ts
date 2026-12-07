// Pure TypeScript mirror of Rust `gd-scanner` (EMA21/50 + SuperTrend + RSI14 + BB/KC Squeeze).
// Computes composite confluence score (-100..+100) for live multi-market scanner docks.

import type { Bar } from "../api/types";
import { computeATR, computeBollinger, computeEMA, computeRSI, computeSuperTrend } from "./chart-math";

export interface ScanCell {
  symbol: string;
  timeframe: string;
  price: number;
  changePct: number;
  bias: "bullish" | "bearish" | "neutral";
  rsi: number | null;
  supertrendBullish: boolean;
  squeezeOn: boolean;
  atr: number | null;
  score: number;
  summary: string;
}

export function scanBars(symbol: string, timeframe: string, bars: Bar[]): ScanCell | null {
  if (bars.length < 30) return null;
  const last = bars.length - 1;
  const price = bars[last]!.close;
  const prevClose = bars[last - 1]?.close ?? bars[last]!.open;
  const changePct = prevClose > 0 ? ((price - prevClose) / prevClose) * 100 : 0;

  const e21 = computeEMA(bars, 21)[last] ?? null;
  const e50 = computeEMA(bars, 50)[last] ?? null;
  const st = computeSuperTrend(bars, 10, 3.0)[last];
  const stBull = st ? st.dir >= 0 : true;
  const rsiVal = computeRSI(bars, 14)[last] ?? null;
  const atrVal = computeATR(bars, 14)[last] ?? null;
  const bb = computeBollinger(bars, 20, 2.0);
  const bbUp = bb.upper[last] ?? null;
  const bbLo = bb.lower[last] ?? null;
  const bbMid = bb.mid[last] ?? null;

  // BB inside Keltner Channel (1.5 * ATR) = Squeeze ON
  const squeezeOn =
    bbUp !== null &&
    bbLo !== null &&
    bbMid !== null &&
    atrVal !== null &&
    bbUp < bbMid + 1.5 * atrVal &&
    bbLo > bbMid - 1.5 * atrVal;

  let score = stBull ? 35 : -35;
  if (e21 !== null) score += price >= e21 ? 20 : -20;
  if (e21 !== null && e50 !== null) score += e21 >= e50 ? 25 : -25;
  if (rsiVal !== null) {
    if (rsiVal > 55 && rsiVal < 72) score += 20;
    else if (rsiVal < 45 && rsiVal > 28) score -= 20;
  }
  score = Math.max(-100, Math.min(100, score));
  const bias: ScanCell["bias"] = score >= 25 ? "bullish" : score <= -25 ? "bearish" : "neutral";

  const tags: string[] = [stBull ? "Trend ↑" : "Trend ↓"];
  if (rsiVal !== null) {
    if (rsiVal >= 70) tags.push(`RSI ${Math.round(rsiVal)} OB`);
    else if (rsiVal <= 30) tags.push(`RSI ${Math.round(rsiVal)} OS`);
    else tags.push(`RSI ${Math.round(rsiVal)}`);
  }
  if (squeezeOn) tags.push("Squeeze");

  return {
    symbol,
    timeframe,
    price,
    changePct,
    bias,
    rsi: rsiVal,
    supertrendBullish: stBull,
    squeezeOn,
    atr: atrVal,
    score,
    summary: tags.join(" · "),
  };
}
