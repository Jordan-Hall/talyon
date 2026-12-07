import { describe, expect, it } from "vitest";
import { compareLine } from "./compare";

const bar = (time: number, close: number) => ({ time, open: close, high: close, low: close, close });

describe("comparing two markets", () => {
  it("starts both level at the left edge and scales the other's move to this chart", () => {
    const line = compareLine([bar(1, 90), bar(2, 100), bar(3, 101)], [bar(1, 10), bar(2, 20), bar(3, 22)], 1);
    expect(line.values[1]).toBe(100);
    expect(line.values[2]).toBeCloseTo(110);
    expect(line.percents[2]).toBeCloseTo(10);
  });
  it("carries the last price over a closed market and never reads a later one", () => {
    const line = compareLine([bar(1, 100), bar(2, 100), bar(3, 100)], [bar(1, 50), bar(4, 75)], 0);
    expect(line.values).toEqual([100, 100, 100]);
  });
  it("draws nothing where the other market has no price yet", () => {
    expect(compareLine([bar(1, 100), bar(5, 100)], [bar(4, 50)], 0).values).toEqual([null, 100]);
    expect(compareLine([bar(1, 100)], [], 0).values).toEqual([null]);
  });
});
