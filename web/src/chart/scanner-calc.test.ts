import { describe, expect, it } from "vitest";
import type { Bar } from "../api/types";
import { scanBars } from "./scanner-calc";

describe("scanner-calc confluence matrix", () => {
  it("scores a clean uptrend strongly bullish", () => {
    const bars: Bar[] = Array.from({ length: 60 }, (_, i) => ({
      time: 1_795_800_000 + i * 900,
      open: 3500 + i * 2,
      high: 3503 + i * 2,
      low: 3499 + i * 2,
      close: 3502 + i * 2,
    }));
    const cell = scanBars("XAUUSD", "M15", bars);
    expect(cell).not.toBeNull();
    expect(cell!.bias).toBe("bullish");
    expect(cell!.score).toBeGreaterThanOrEqual(50);
  });

  it("scores a clean downtrend strongly bearish", () => {
    const bars: Bar[] = Array.from({ length: 60 }, (_, i) => ({
      time: 1_795_800_000 + i * 900,
      open: 3700 - i * 2,
      high: 3701 - i * 2,
      low: 3697 - i * 2,
      close: 3698 - i * 2,
    }));
    const cell = scanBars("XAUUSD", "M15", bars);
    expect(cell).not.toBeNull();
    expect(cell!.bias).toBe("bearish");
    expect(cell!.score).toBeLessThanOrEqual(-50);
  });
});
