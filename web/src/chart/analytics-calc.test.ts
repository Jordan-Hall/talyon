import { describe, expect, it } from "vitest";
import { computeExecutionQuality } from "./analytics-calc";

describe("analytics-calc execution quality & session heatmap", () => {
  it("flags losing UTC hours and computes profit factor, avg R, and capture %", () => {
    const baseDay = Date.UTC(2026, 10, 20, 0, 0, 0);
    const report = computeExecutionQuality([
      // 3 losses at 02:00 UTC (Asia) -> flagged losing hour
      { id: 1, symbol: "XAUUSD", side: "buy", openedMs: baseDay + 2 * 3600_000, closedMs: baseDay + 2 * 3600_000 + 600_000, profit: -100, lots: 0.1, openPrice: 3650, closePrice: 3640, stopLoss: 3640, takeProfit: 3670 },
      { id: 2, symbol: "XAUUSD", side: "buy", openedMs: baseDay + 2 * 3600_000, closedMs: baseDay + 2 * 3600_000 + 600_000, profit: -100, lots: 0.1, openPrice: 3650, closePrice: 3640, stopLoss: 3640, takeProfit: 3670 },
      { id: 3, symbol: "XAUUSD", side: "buy", openedMs: baseDay + 2 * 3600_000, closedMs: baseDay + 2 * 3600_000 + 600_000, profit: -100, lots: 0.1, openPrice: 3650, closePrice: 3640, stopLoss: 3640, takeProfit: 3670 },
      // 2 strong winners at 13:00 UTC (NY Overlap)
      { id: 4, symbol: "XAUUSD", side: "buy", openedMs: baseDay + 13 * 3600_000, closedMs: baseDay + 13 * 3600_000 + 600_000, profit: 300, lots: 0.1, openPrice: 3650, closePrice: 3670, stopLoss: 3640, takeProfit: 3670 },
      { id: 5, symbol: "XAUUSD", side: "buy", openedMs: baseDay + 13 * 3600_000, closedMs: baseDay + 13 * 3600_000 + 600_000, profit: 200, lots: 0.1, openPrice: 3650, closePrice: 3665, stopLoss: 3640, takeProfit: 3670 },
    ]);

    expect(report.trades).toBe(5);
    expect(report.winRatePct).toBe(40);
    expect(report.profitFactor).toBeCloseTo(1.67, 1);
    expect(report.losingUtcHours).toEqual([2]);
    expect(report.avgTargetCapturePct).toBeCloseTo(87.5, 1);
  });
});
