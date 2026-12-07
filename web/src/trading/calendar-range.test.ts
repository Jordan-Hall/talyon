import { describe, expect, it } from "vitest";
import { monthGrid, spanDays, stepSpan, utcDay } from "./calendar-range";

const sun6Dec = Date.UTC(2026, 11, 6, 15);

describe("calendar spans", () => {
  it("a week runs Monday to Sunday around the chosen day", () => {
    const w = spanDays("Week", sun6Dec);
    expect(w).toHaveLength(7);
    expect(w[0]).toBe(Date.UTC(2026, 10, 30));
    expect(w[6]).toBe(Date.UTC(2026, 11, 6));
  });
  it("the month grid is Monday first and padded", () => {
    const g = monthGrid(sun6Dec);
    expect(g[0]?.[0]).toBeNull();
    expect(g[0]?.[1]).toBe(Date.UTC(2026, 11, 1));
    expect(g.flat().filter((d) => d !== null)).toHaveLength(31);
    g.forEach((r) => expect(r).toHaveLength(7));
  });
  it("steps move by the span and clamp the month end", () => {
    expect(stepSpan("Month", Date.UTC(2027, 0, 31), 1)).toBe(Date.UTC(2027, 1, 28));
    expect(stepSpan("Week", sun6Dec, -1)).toBe(Date.UTC(2026, 10, 29));
    expect(utcDay(sun6Dec)).toBe(Date.UTC(2026, 11, 6));
  });
});
