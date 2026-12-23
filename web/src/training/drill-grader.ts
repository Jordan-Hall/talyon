// Recorded market candles and grading engines for Interactive Chart Drills
// ("Mark the Chart") and the Bar-by-Bar Replay Simulator ("Play the Trade").

import type { CandleBar } from "../chart/chart-math";
import { GOLD_H1, GOLD_H1_SWINGS, GOLD_M15 } from "./drill-candles";

export interface ChartDrillScenario {
  id: string;
  trackId: string;
  title: string;
  mode: "mark" | "replay";
  symbol: string;
  timeframe: string;
  prompt: string;
  targetPrice?: number;
  tolerance?: number;
  targetLabel?: string;
  initialRevealCount: number;
  bars: CandleBar[];
}

export interface MarkGrade {
  passed: boolean;
  scorePct: number;
  delta: number;
  feedback: string;
}

export interface ReplayTrade {
  side: "buy" | "sell";
  entryBar: number;
  entryPrice: number;
  sl: number;
  /** The stop the trade was opened with: 1R stays that distance after the stop moves. */
  firstSl?: number;
  tp: number;
  riskPct: number;
  exitBar?: number;
  exitPrice?: number;
  outcomeR?: number;
  mfeR: number;
  maeR: number;
  movedToBe: boolean;
  reason?: string;
}

export interface ReplayGrade {
  passed: boolean;
  scorePct: number;
  totalR: number;
  maxRiskPct: number;
  tradesCount: number;
  disciplinedSlTp: boolean;
  summary: string;
}

type Row = readonly [number, number, number, number, number, number];
const toBars = (rows: readonly Row[]): CandleBar[] =>
  rows.map(([time, open, high, low, close, volume]) => ({ time, open, high, low, close, volume }));

/** Real XAU/USD H1 candles: an uptrend, then a break of its last higher low. */
export const goldStructureBars = (): CandleBar[] => toBars(GOLD_H1);

export const TRAINING_DRILLS: readonly ChartDrillScenario[] = [
  {
    id: "mark:xau-bos-hl",
    trackId: "03-charting",
    title: "Mark the Chart: XAU/USD Higher-Low Break of Structure (BOS)",
    mode: "mark",
    symbol: "XAUUSD",
    timeframe: "H1",
    prompt:
      "Real gold H1 candles, 24 to 28 July 2026. Click or enter the key Higher Low (HL) support level whose bearish break confirmed the trend shift (BOS).",
    targetPrice: GOLD_H1_SWINGS.higherLow,
    tolerance: 3.5,
    targetLabel: "Higher Low (HL) that broke",
    initialRevealCount: 36,
    bars: goldStructureBars(),
  },
  {
    id: "replay:graduation-challenge",
    trackId: "02-trade-management",
    title: "Play the Trade: London Session Replay Challenge",
    mode: "replay",
    symbol: "XAUUSD",
    timeframe: "M15",
    prompt:
      "Real gold M15 candles, 14 July 2026. Step forward bar-by-bar with zero future candles revealed. Execute at least 1 trade with a mandatory Stop Loss, Take Profit (>= 1.5R), and <= 1.0% risk per trade to earn your Readiness Certificate.",
    initialRevealCount: 14,
    bars: toBars(GOLD_M15),
  },
];

export function gradeChartMark(scenario: ChartDrillScenario, markedPrice: number): MarkGrade {
  const target = scenario.targetPrice ?? 0;
  const tol = scenario.tolerance ?? 3.0;
  const delta = Math.abs(markedPrice - target);
  if (!Number.isFinite(markedPrice) || markedPrice <= 0) {
    return { passed: false, scorePct: 0, delta: Infinity, feedback: "Mark a valid price level on the chart." };
  }
  if (delta <= tol) {
    const scorePct = Math.round(100 - (delta / tol) * 20);
    return {
      passed: true,
      scorePct: Math.max(80, Math.min(100, scorePct)),
      delta: Number(delta.toFixed(2)),
      feedback: `Spot on! Your mark (${markedPrice.toFixed(2)}) is within $${delta.toFixed(2)} of the ${scenario.targetLabel} (${target.toFixed(2)}).`,
    };
  }
  const scorePct = Math.max(0, Math.round(70 - (delta - tol) * 4));
  return {
    passed: false,
    scorePct,
    delta: Number(delta.toFixed(2)),
    feedback: `Off by $${delta.toFixed(2)}. Look for the swing low formed between the highest high (${GOLD_H1_SWINGS.higherHigh.toFixed(2)}) and the lower high (${GOLD_H1_SWINGS.lowerHigh.toFixed(2)}) around ${target.toFixed(2)} — that is where structure broke.`,
  };
}

/** What 1R is for this trade, in price. */
export const riskOf = (t: ReplayTrade): number => Math.abs(t.entryPrice - (t.firstSl ?? t.sl));

export function stepReplayPosition(trade: ReplayTrade, barIndex: number, bar: CandleBar): ReplayTrade {
  if (trade.exitBar !== undefined) return trade;
  const riskDist = riskOf(trade);
  if (riskDist <= 0) return trade;

  const isBuy = trade.side === "buy";
  const favDist = isBuy ? bar.high - trade.entryPrice : trade.entryPrice - bar.low;
  const advDist = isBuy ? trade.entryPrice - bar.low : bar.high - trade.entryPrice;
  const mfeR = Math.max(trade.mfeR, favDist / riskDist);
  const maeR = Math.max(trade.maeR, advDist / riskDist);

  const hitSl = isBuy ? bar.low <= trade.sl : bar.high >= trade.sl;
  const hitTp = isBuy ? bar.high >= trade.tp : bar.low <= trade.tp;

  if (hitSl) {
    const exitPrice = trade.sl;
    const outcomeR = isBuy ? (exitPrice - trade.entryPrice) / riskDist : (trade.entryPrice - exitPrice) / riskDist;
    return {
      ...trade,
      mfeR: Number(mfeR.toFixed(2)),
      maeR: Number(maeR.toFixed(2)),
      exitBar: barIndex,
      exitPrice,
      outcomeR: Number(outcomeR.toFixed(2)),
      reason: trade.movedToBe && Math.abs(outcomeR) < 0.05 ? "Closed at Breakeven" : "Stop Loss hit",
    };
  }
  if (hitTp) {
    const exitPrice = trade.tp;
    const outcomeR = isBuy ? (exitPrice - trade.entryPrice) / riskDist : (trade.entryPrice - exitPrice) / riskDist;
    return {
      ...trade,
      mfeR: Number(mfeR.toFixed(2)),
      maeR: Number(maeR.toFixed(2)),
      exitBar: barIndex,
      exitPrice,
      outcomeR: Number(outcomeR.toFixed(2)),
      reason: "Take Profit hit",
    };
  }
  return {
    ...trade,
    mfeR: Number(mfeR.toFixed(2)),
    maeR: Number(maeR.toFixed(2)),
  };
}

export function gradeReplaySession(trades: ReplayTrade[]): ReplayGrade {
  if (trades.length === 0) {
    return {
      passed: false,
      scorePct: 0,
      totalR: 0,
      maxRiskPct: 0,
      tradesCount: 0,
      disciplinedSlTp: false,
      summary: "Place at least one disciplined trade with Stop Loss and Take Profit before grading.",
    };
  }
  const maxRiskPct = Math.max(...trades.map((t) => t.riskPct));
  const totalR = Number(trades.reduce((acc, t) => acc + (t.outcomeR ?? 0), 0).toFixed(2));
  const disciplinedSlTp = trades.every((t) => {
    const risk = riskOf(t);
    const reward = Math.abs(t.tp - t.entryPrice);
    return risk > 0 && reward / risk >= 1.45;
  });

  let score = 40;
  if (maxRiskPct <= 1.0) score += 30;
  if (disciplinedSlTp) score += 20;
  if (totalR > 0) score += 10;
  else if (totalR >= -1.0) score += 5;

  const passed = maxRiskPct <= 1.0 && disciplinedSlTp && totalR >= -1.0;
  const summary = passed
    ? `Passed (${score}/100): ${trades.length} trade(s), net ${totalR >= 0 ? "+" : ""}${totalR.toFixed(2)}R, max risk ${maxRiskPct.toFixed(2)}% with >=1.5R targets.`
    : `Needs discipline (${score}/100): keep risk <= 1.0% (used ${maxRiskPct.toFixed(2)}%) and plan >= 1.5R reward-to-risk on every trade.`;

  return {
    passed,
    scorePct: Math.min(100, score),
    totalR,
    maxRiskPct,
    tradesCount: trades.length,
    disciplinedSlTp,
    summary,
  };
}
