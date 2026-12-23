import { describe, expect, it } from "vitest";
import {
  TRAINING_DRILLS,
  gradeChartMark,
  gradeReplaySession,
  stepReplayPosition,
  type ReplayTrade,
} from "./drill-grader";

describe("training drill grader", () => {
  it("grades a chart structure mark inside and outside tolerance", () => {
    const drill = TRAINING_DRILLS[0]!;
    const ok = gradeChartMark(drill, drill.targetPrice! + 1);
    expect(ok.passed).toBe(true);
    expect(ok.scorePct).toBeGreaterThanOrEqual(80);

    const miss = gradeChartMark(drill, drill.targetPrice! + 20);
    expect(miss.passed).toBe(false);
    expect(miss.delta).toBeGreaterThan(10);
  });

  it("asks about the real low the recorded candles then break", () => {
    const { bars, targetPrice, initialRevealCount } = TRAINING_DRILLS[0]!;
    const shown = bars.slice(0, initialRevealCount);
    expect(shown.some((b) => b.low === targetPrice)).toBe(true);
    expect(shown.some((b) => b.close < targetPrice!)).toBe(true);
    for (const d of TRAINING_DRILLS) {
      expect(d.bars.every((b, i) => b.low <= Math.min(b.open, b.close) && b.high >= Math.max(b.open, b.close) && (i === 0 || b.time > d.bars[i - 1]!.time))).toBe(true);
    }
  });

  it("steps a replay position forward and detects TP/SL hits without lookahead", () => {
    const trade: ReplayTrade = {
      side: "buy",
      entryBar: 12,
      entryPrice: 2642,
      sl: 2636,
      tp: 2654,
      riskPct: 0.5,
      mfeR: 0,
      maeR: 0,
      movedToBe: false,
    };
    const next = stepReplayPosition(trade, 13, {
      time: 1000,
      open: 2642,
      high: 2656,
      low: 2641,
      close: 2655,
      volume: 1000,
    });
    expect(next.exitBar).toBe(13);
    expect(next.outcomeR).toBeCloseTo(2.0, 2);
    expect(next.reason).toBe("Take Profit hit");
  });

  it("fails replay session when risk exceeds 1.0% even on a winning trade", () => {
    const reckless: ReplayTrade[] = [
      {
        side: "buy",
        entryBar: 14,
        entryPrice: 2648,
        sl: 2642,
        tp: 2660,
        riskPct: 2.5,
        exitBar: 20,
        exitPrice: 2660,
        outcomeR: 2.0,
        mfeR: 2.1,
        maeR: 0.2,
        movedToBe: false,
      },
    ];
    const graded = gradeReplaySession(reckless);
    expect(graded.passed).toBe(false);

    const disciplined = gradeReplaySession([{ ...reckless[0]!, riskPct: 0.5 }]);
    expect(disciplined.passed).toBe(true);
    expect(disciplined.scorePct).toBe(100);
  });

  it("closes a trade whose stop was moved to the entry, and still grades its first risk", () => {
    const open = { side: "buy" as const, entryBar: 0, entryPrice: 100, sl: 100, firstSl: 98, tp: 104, riskPct: 0.5, mfeR: 0, maeR: 0, movedToBe: true };
    const bar = (high: number, low: number) => ({ time: 0, open: 101, high, low, close: 101, volume: 1 });
    expect(stepReplayPosition(open, 1, bar(102, 101)).exitBar).toBeUndefined();
    const flat = stepReplayPosition(open, 2, bar(101, 99.5));
    expect(flat).toMatchObject({ exitBar: 2, exitPrice: 100, outcomeR: 0, reason: "Closed at Breakeven" });
    expect(stepReplayPosition(open, 2, bar(104.5, 101)).outcomeR).toBe(2);
    expect(gradeReplaySession([flat]).disciplinedSlTp).toBe(true);
  });
});
