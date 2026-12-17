import { describe, expect, it } from "vitest";
import { formatScaleLabel, priceToY, yToPrice } from "./chart-math";

describe("chart-math scale modes", () => {
  it("inverts priceToY and yToPrice round-trip in inverted mode", () => {
    const minP = 100;
    const maxP = 200;
    const h = 400;
    // In inverted mode, minP sits at y=0 (top) and maxP sits at y=400 (bottom)
    expect(priceToY(100, minP, maxP, h, "inverted")).toBeCloseTo(0, 6);
    expect(priceToY(200, minP, maxP, h, "inverted")).toBeCloseTo(400, 6);
    expect(priceToY(125, minP, maxP, h, "inverted")).toBeCloseTo(100, 6);
    expect(yToPrice(100, minP, maxP, h, "inverted")).toBeCloseTo(125, 6);
  });

  it("round-trips linear and log scales accurately", () => {
    for (const mode of ["linear", "log", "percent", "indexed100"] as const) {
      const y = priceToY(150, 100, 200, 400, mode);
      expect(yToPrice(y, 100, 200, 400, mode)).toBeCloseTo(150, 5);
    }
  });

  it("formats percent and indexed100 labels relative to basePrice", () => {
    expect(formatScaleLabel(110, 100, "percent", "110.00")).toBe("+10.00%");
    expect(formatScaleLabel(95, 100, "percent", "95.00")).toBe("-5.00%");
    expect(formatScaleLabel(110, 100, "indexed100", "110.00")).toBe("110.00");
    expect(formatScaleLabel(110, 100, "linear", "110.00")).toBe("110.00");
    expect(formatScaleLabel(110, 100, "inverted", "110.00")).toBe("110.00");
  });
});
