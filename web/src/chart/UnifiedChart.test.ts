import { describe, expect, it } from "vitest";
import {
  computeATR,
  computeBollinger,
  computeEMA,
  computeHeikinAshi,
  computeMACD,
  computeRangeBars,
  computeRenko,
  computeRiskReward,
  computeRSI,
  computeSessionLevels,
  computeSMA,
  computeSuperTrend,
  computeVWAP,
  priceToY,
  yToPrice,
  type CandleBar,
} from "./chart-math";

function sampleBars(n = 40): CandleBar[] {
  return Array.from({ length: n }, (_, i) => {
    const o = 2000 + i * 2.5;
    return { time: 1_700_000_000 + i * 900, open: o, high: o + 4, low: o - 2, close: o + 2.5, volume: 100 + i * 3 };
  });
}

describe("UnifiedChart pure math", () => {
  it("computes Heikin Ashi, Renko, and Range bars accurately", () => {
    const bars = sampleBars(40);
    const ha = computeHeikinAshi(bars);
    expect(ha).toHaveLength(40);
    expect(ha.every((b) => b.high >= Math.max(b.open, b.close) && b.low <= Math.min(b.open, b.close))).toBe(true);

    const renko = computeRenko(bars, 5);
    expect(renko.length).toBeGreaterThan(10);
    expect(renko.every((b) => Math.abs(b.close - b.open) === 5)).toBe(true);

    const range = computeRangeBars(bars, 10);
    expect(range.length).toBeGreaterThan(0);
  });

  it("round-trips Log scale coordinates accurately", () => {
    const y = priceToY(2050, 2000, 2200, 400, "log");
    const back = yToPrice(y, 2000, 2200, 400, "log");
    expect(Math.abs(back - 2050)).toBeLessThan(0.05);
  });

  it("calculates Risk-Reward ratio and auto lot sizing", () => {
    const rr = computeRiskReward(true, 2500, 2495, 2515, 10_000, 1.0, 0.01, 1.0);
    expect(rr.rrRatio).toBeCloseTo(3.0, 5);
    expect(rr.suggestedLots).toBeCloseTo(0.2, 5);
  });

  it("computes EMA, SMA, Bollinger, VWAP, SuperTrend, RSI, MACD, ATR, and session levels", () => {
    const bars = sampleBars(120);
    const ema = computeEMA(bars, 20);
    const sma = computeSMA(bars, 20);
    const bb = computeBollinger(bars, 20, 2);
    const vwap = computeVWAP(bars);
    const st = computeSuperTrend(bars, 10, 3);
    const rsi = computeRSI(bars, 14);
    const macd = computeMACD(bars, 12, 26, 9);
    const atr = computeATR(bars, 14);
    const levels = computeSessionLevels(bars);

    expect(ema[18]).toBeNull();
    expect(ema[19]).not.toBeNull();
    expect(sma[19]).toBeCloseTo(ema[19]!, 4);
    expect(bb.upper[19]!).toBeGreaterThan(bb.mid[19]!);
    expect(bb.lower[19]!).toBeLessThan(bb.mid[19]!);
    expect(vwap[0]).not.toBeNull();
    expect(st[30]!.value).not.toBeNull();
    expect(st[30]!.dir).toBe(1);
    expect(rsi[20]!).toBeGreaterThan(90);
    expect(macd.line[40]).not.toBeNull();
    expect(macd.signal[40]).not.toBeNull();
    expect(macd.hist[40]).not.toBeNull();
    expect(atr[20]!).toBeGreaterThan(0);
    expect(levels.pdh).not.toBeNull();
    expect(levels.pdl).not.toBeNull();
    expect(levels.dayOpen).not.toBeNull();
  });
});
