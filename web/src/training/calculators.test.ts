import { describe, expect, it } from "vitest";
import {
  calculateExpectancy,
  calculatePositionSize,
  getMarketSessions,
  runMonteCarloRiskOfRuin,
} from "./calculators";

describe("training calculators", () => {
  it("computes exact XAUUSD position size and prop-safe flag", () => {
    const res = calculatePositionSize({
      balance: 10_000,
      riskPct: 1.0,
      entryPrice: 2650,
      stopPrice: 2642, // $8 stop -> $800 per 1.00 lot -> 0.125 raw -> 0.12 lots
      contractSize: 100,
    });
    expect(res.riskMoney).toBeCloseTo(100, 2);
    expect(res.stopDistance).toBeCloseTo(8, 2);
    expect(res.lots).toBe(0.12);
    expect(res.effectiveRiskMoney).toBeCloseTo(96, 2);
    expect(res.propSafe).toBe(true);
    expect(res.warning).toBeNull();
  });

  it("warns when risk exceeds 2% or stop is too wide for minimum lot", () => {
    const highRisk = calculatePositionSize({
      balance: 10_000,
      riskPct: 4.0,
      entryPrice: 2650,
      stopPrice: 2645,
      contractSize: 100,
    });
    expect(highRisk.propSafe).toBe(false);
    expect(highRisk.warning).toContain("2%");

    const tinyAccount = calculatePositionSize({
      balance: 200,
      riskPct: 0.5, // $1 risk
      entryPrice: 2650,
      stopPrice: 2640, // $10/0.01 lot -> needs 0.001 lot
      contractSize: 100,
    });
    expect(tinyAccount.lots).toBe(0);
    expect(tinyAccount.warning).toContain("too wide");
  });

  it("computes expectancy and breakeven win rate", () => {
    const exp = calculateExpectancy({
      winRatePct: 45,
      rewardToRisk: 2.0,
      riskPctPerTrade: 0.5,
      tradesCount: 100,
    });
    expect(exp.expectancyR).toBeCloseTo(0.35, 3);
    expect(exp.breakevenWinRatePct).toBeCloseTo(33.33, 1);
    expect(exp.projectedReturnPct).toBeCloseTo(17.5, 1);
  });

  it("runs deterministic Monte Carlo Risk-of-Ruin simulation", () => {
    const safe = runMonteCarloRiskOfRuin({
      winRatePct: 50,
      rewardToRisk: 2.0,
      riskPctPerTrade: 0.5,
      tradesPerRun: 80,
      runs: 200,
      ruinDrawdownPct: 10,
      seed: 42,
    });
    const reckless = runMonteCarloRiskOfRuin({
      winRatePct: 50,
      rewardToRisk: 2.0,
      riskPctPerTrade: 4.0,
      tradesPerRun: 80,
      runs: 200,
      ruinDrawdownPct: 10,
      seed: 42,
    });
    expect(reckless.ruinProbabilityPct).toBeGreaterThan(safe.ruinProbabilityPct);
    expect(safe.sampleCurves.length).toBe(5);
  });

  it("detects London/NY overlap correctly", () => {
    const overlap = getMarketSessions(new Date("2026-11-28T13:30:00Z"));
    expect(overlap.overlapActive).toBe(true);
    expect(overlap.utcClock).toBe("13:30 UTC");
    const offOverlap = getMarketSessions(new Date("2026-11-28T03:00:00Z"));
    expect(offOverlap.overlapActive).toBe(false);
  });
});
