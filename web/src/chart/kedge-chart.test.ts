import { describe, expect, it } from "vitest";
import { createKedgeChart, formatAxisTime, inferPrecision, niceStep } from "./kedge-chart";

describe("Kedge zero-licence web chart engine", () => {
  it("computes clean human-readable price steps and precision", () => {
    expect(niceStep(100, 5)).toBe(20);
    expect(niceStep(12.5, 5)).toBe(2.5);
    expect(inferPrecision([{ time: 1, open: 1.1, high: 1.2, low: 1.0, close: 1.15 }])).toBe(5);
    expect(inferPrecision([{ time: 1, open: 3200, high: 3210, low: 3195, close: 3205 }])).toBe(2);
    expect(formatAxisTime(1700000000, 3600)).toMatch(/^\d{2}:\d{2}$/);
  });

  it("maps logical bar indices and prices deterministically without third-party libs", () => {
    const host = document.createElement("div");
    Object.defineProperty(host, "clientWidth", { value: 668, configurable: true });
    Object.defineProperty(host, "clientHeight", { value: 426, configurable: true });
    const chart = createKedgeChart(host, { rightOffset: 4 });
    const bars = Array.from({ length: 40 }, (_, i) => ({
      time: 1700000000 + i * 60,
      open: 3000 + i,
      high: 3002 + i,
      low: 2998 + i,
      close: 3001 + i,
    }));
    chart.candles().setData(bars);
    const ts = chart.timeScale();
    expect(ts.width()).toBe(600);
    expect(chart.paneHeight()).toBe(400);

    ts.setVisibleLogicalRange({ from: 0, to: 30 });
    expect(ts.logicalToCoordinate(0)).toBeCloseTo(0, 3);
    expect(ts.logicalToCoordinate(15)).toBeCloseTo(300, 3);
    expect(ts.logicalToCoordinate(30)).toBeCloseTo(600, 3);
    expect(ts.coordinateToLogical(300)).toBeCloseTo(15, 3);

    const y = chart.candles().priceToCoordinate(3015);
    expect(y).not.toBeNull();
    expect(chart.candles().coordinateToPrice(y!)).toBeCloseTo(3015, 4);

    chart.remove();
  });
});
