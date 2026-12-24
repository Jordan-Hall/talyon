import { expect, it } from "vitest";
import type { CoreState } from "../api/trading";
import { dayResult } from "./day-result";

const midnight = 1_766_361_600; // 2025-12-22 00:00 UTC
const deal = (time: number, profit: number) => ({ time, profit, swap: 0, commission: 0 });
const position = (profit: number) => ({ profit, swap: -1, commission: -2 }) as unknown as CoreState["positions"][number];

it("counts what closed since midnight UTC and what is open now", () => {
  const day = dayResult([deal(midnight - 1, 500), deal(midnight, -100), deal(midnight + 60, 40)], { balance: 9_940, positions: [position(33)] }, (midnight + 3600) * 1000);
  expect(day.money).toBe(-30);
  // The day began with 10,000.
  expect(day.pct).toBeCloseTo(-0.3);
});

it("gives no percentage of an account that began empty", () => {
  expect(dayResult([], { balance: 0, positions: [] }, midnight * 1000)).toEqual({ money: 0, pct: null });
});
