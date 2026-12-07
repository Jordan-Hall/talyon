import { describe, expect, it } from "vitest";
import fs from "node:fs";
import path from "node:path";
import {
  AXIS_LINE_HEIGHT,
  decimalsFor,
  fallbackDigits,
  formatPrice,
  niceStep,
  priceAxis,
  priceAxisTicks,
  wantedLabels,
} from "./priceAxis";

const texts = (ticks: { text: string }[]) => ticks.map((t) => t.text);

/**
 * The web price axis is held to the same numbers as the Android one. The first
 * three blocks reuse the inputs and expected values of the Android unit tests
 * (ChartStateTest, AxisStepsTest, PriceTicksTest); the rest are worked from the
 * same rule for the markets members actually chart.
 */
describe("niceStep (Android ChartStateTest / AxisStepsTest)", () => {
  it("picks the same steps as Android", () => {
    expect(niceStep(6.0)).toBe(1.0);
    expect(niceStep(3.0)).toBe(0.5);
    expect(niceStep(100.0)).toBe(20.0);
    expect(niceStep(3000.0)).toBe(500.0);
    expect(niceStep(3250.0, 12)).toBe(300.0);
  });

  it("rounds the step up, so never more lines than asked for", () => {
    const lines = (range: number, step: number) => Math.trunc(range / step);
    const ladder = [1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0];
    for (const [range, wanted] of [[0.005, 6], [0.5, 6], [45.0, 8], [3250.0, 12], [250_000.0, 10]] as const) {
      const step = niceStep(range, wanted);
      const norm = step / 10 ** Math.floor(Math.log10(step));
      expect(ladder.some((l) => Math.abs(l - norm) < 1e-9)).toBe(true);
      expect(lines(range, step)).toBeGreaterThanOrEqual(2);
      expect(lines(range, step)).toBeLessThanOrEqual(wanted);
    }
    for (const [range, wanted] of [[30.0, 22], [2462.0, 22], [100.0, 18], [0.0123, 20]] as const) {
      const n = lines(range, niceStep(range, wanted));
      expect(n).toBeGreaterThanOrEqual(wanted * 0.6);
      expect(n).toBeLessThanOrEqual(wanted);
    }
  });

  it("never divides by zero on a degenerate range", () => {
    expect(niceStep(0.0, 6)).toBe(1);
    expect(niceStep(-5.0, 6)).toBe(1);
    expect(niceStep(100.0, 0)).toBeGreaterThan(0);
  });
});

describe("decimalsFor (Android AxisStepsTest)", () => {
  it("keeps a decimal for fractional steps", () => {
    expect(decimalsFor(5.0)).toBe(0);
    expect(decimalsFor(1.5)).toBe(1);
    expect(decimalsFor(2.5)).toBe(1);
    expect(decimalsFor(0.25)).toBe(2);
    expect(decimalsFor(0.005)).toBe(3);
  });
});

describe("priceAxisTicks (Android PriceTicksTest)", () => {
  it("a gold window returns evenly spaced labels on a round step", () => {
    const ticks = priceAxisTicks(4210.0, 4310.0, 10, 2);
    expect(texts(ticks)).toEqual([
      "4210.00", "4220.00", "4230.00", "4240.00", "4250.00", "4260.00",
      "4270.00", "4280.00", "4290.00", "4300.00", "4310.00",
    ]);
  });

  it("never more labels than asked for, plus the both-ends boundary", () => {
    for (const max of [4310.0, 76500.0, 1.2345, 0.05]) {
      const ticks = priceAxisTicks(Math.max(0, max - max * 0.02), max, 8, 2);
      expect(ticks.length).toBeLessThanOrEqual(9);
    }
  });

  it("respects the instrument precision on a whole-number step", () => {
    expect(texts(priceAxisTicks(4290.0, 4300.0, 6, 2))).toEqual([
      "4290.00", "4292.00", "4294.00", "4296.00", "4298.00", "4300.00",
    ]);
  });

  it("a sub-penny instrument keeps its decimals", () => {
    expect(texts(priceAxisTicks(1.2, 1.21, 6, 5))).toEqual([
      "1.20000", "1.20200", "1.20400", "1.20600", "1.20800", "1.21000",
    ]);
  });

  it("no float dust in the labels", () => {
    const ticks = priceAxisTicks(0.0, 1.0, 12, 1);
    expect(texts(ticks)).toEqual(["0.0", "0.1", "0.2", "0.3", "0.4", "0.5", "0.6", "0.7", "0.8", "0.9", "1.0"]);
    expect(ticks[3]!.value).toBe(0.30000000000000004); // 3 * 0.1, snapped to the grid like Android
  });

  it("a degenerate window is empty, not a crash", () => {
    expect(priceAxisTicks(100.0, 100.0, 8, 2)).toEqual([]);
    expect(priceAxisTicks(100.0, 50.0, 8, 2)).toEqual([]);
    expect(priceAxisTicks(0.0, 100.0, 0, 2)).toEqual([]);
    expect(priceAxisTicks(Number.NaN, 100.0, 8, 2)).toEqual([]);
  });
});

describe("wantedLabels (ChartCanvas.drawGrid)", () => {
  it("is one label per line and a half of text, between 3 and 24", () => {
    expect(AXIS_LINE_HEIGHT).toBe(1.5);
    expect(wantedLabels(496, 15.75)).toBe(24);
    expect(wantedLabels(300, 15.75)).toBe(19);
    expect(wantedLabels(100, 15.75)).toBe(6);
    expect(wantedLabels(30, 15.75)).toBe(3);
    expect(wantedLabels(0, 15.75)).toBe(3);
    expect(wantedLabels(300, 0)).toBe(3);
  });
});

describe("priceAxis for the markets members chart", () => {
  it("gold, 2 digits near 4000: pennies on every label", () => {
    const axis = priceAxis({ min: 4285.37, max: 4301.92, plotHeightPx: 496, lineHeightPx: 15.75, digits: 2 });
    expect(axis.step).toBeCloseTo(0.8, 12);
    expect(axis.decimals).toBe(2);
    expect(axis.ticks).toHaveLength(21);
    expect(texts(axis.ticks).slice(0, 3)).toEqual(["4285.60", "4286.40", "4287.20"]);
    expect(axis.ticks.at(-1)!.text).toBe("4301.60");
  });

  it("BTC, 2 digits near 59000", () => {
    const axis = priceAxis({ min: 58800, max: 59650, plotHeightPx: 190, lineHeightPx: 15.75, digits: 2 });
    expect(axis.step).toBe(80);
    expect(axis.decimals).toBe(2);
    expect(texts(axis.ticks)).toEqual([
      "58800.00", "58880.00", "58960.00", "59040.00", "59120.00", "59200.00",
      "59280.00", "59360.00", "59440.00", "59520.00", "59600.00",
    ]);
  });

  it("EURUSD, 5 digits: down to the point", () => {
    const axis = priceAxis({ min: 1.08312, max: 1.08547, plotHeightPx: 290, lineHeightPx: 15.75, digits: 5 });
    expect(axis.step).toBeCloseTo(0.00015, 12);
    expect(axis.decimals).toBe(5);
    expect(axis.ticks).toHaveLength(16);
    expect(texts(axis.ticks).slice(0, 3)).toEqual(["1.08315", "1.08330", "1.08345"]);
    expect(axis.ticks.at(-1)!.text).toBe("1.08540");
  });

  it("USDJPY, 3 digits", () => {
    const axis = priceAxis({ min: 151.204, max: 152.037, plotHeightPx: 320, lineHeightPx: 15.75, digits: 3 });
    expect(axis.step).toBeCloseTo(0.05, 12);
    expect(axis.decimals).toBe(3);
    expect(axis.ticks).toHaveLength(16);
    expect(texts(axis.ticks).slice(0, 3)).toEqual(["151.250", "151.300", "151.350"]);
    expect(axis.ticks.at(-1)!.text).toBe("152.000");
  });

  it("an index with 1 digit", () => {
    const axis = priceAxis({ min: 43950.5, max: 44210.3, plotHeightPx: 240, lineHeightPx: 15.75, digits: 1 });
    expect(axis.step).toBe(20);
    expect(axis.decimals).toBe(1);
    expect(axis.ticks).toHaveLength(13);
    expect(axis.ticks[0]!.text).toBe("43960.0");
    expect(axis.ticks.at(-1)!.text).toBe("44200.0");
  });

  it("a fractional step on a whole-number instrument gains the decimal it needs", () => {
    const ticks = priceAxisTicks(100, 109, 6, 0);
    expect(texts(ticks)).toEqual(["100.5", "102.0", "103.5", "105.0", "106.5", "108.0"]);
  });

  it("a very narrow gold window goes finer than the instrument's digits", () => {
    const axis = priceAxis({ min: 4293.101, max: 4293.189, plotHeightPx: 496, lineHeightPx: 15.75, digits: 2 });
    expect(axis.step).toBeCloseTo(0.004, 12);
    expect(axis.decimals).toBe(3);
    expect(axis.ticks).toHaveLength(22);
    expect(axis.ticks[0]!.text).toBe("4293.104");
    expect(axis.ticks.at(-1)!.text).toBe("4293.188");
  });

  it("a very wide window still prints the instrument's digits", () => {
    const axis = priceAxis({ min: 1200, max: 119000, plotHeightPx: 496, lineHeightPx: 15.75, digits: 2 });
    expect(axis.step).toBe(5000);
    expect(axis.decimals).toBe(2);
    expect(axis.ticks).toHaveLength(23);
    expect(axis.ticks[0]!.text).toBe("5000.00");
    expect(axis.ticks.at(-1)!.text).toBe("115000.00");
  });

  it("an empty window has no ticks and keeps the instrument's digits", () => {
    expect(priceAxis({ min: 5, max: 5, plotHeightPx: 496, lineHeightPx: 15.75, digits: 3 })).toEqual({
      ticks: [],
      step: 0,
      decimals: 3,
    });
  });
});

describe("formatPrice (Android price tags: %.{digits}f)", () => {
  it("prints exactly the instrument's digits", () => {
    expect(formatPrice(4293.19, 2)).toBe("4293.19");
    expect(formatPrice(4293.1, 2)).toBe("4293.10");
    expect(formatPrice(59012, 2)).toBe("59012.00");
    expect(formatPrice(1.08345, 5)).toBe("1.08345");
    expect(formatPrice(151.2, 3)).toBe("151.200");
    expect(formatPrice(44210.3, 1)).toBe("44210.3");
    expect(formatPrice(18250, 0)).toBe("18250");
    expect(formatPrice(Number.NaN, 2)).toBe("—");
  });
});

describe("fallbackDigits (no broker spec)", () => {
  it("reads the decimals the feed itself sends", () => {
    expect(fallbackDigits([4293.19, 4290.5, 4288])).toBe(2);
    expect(fallbackDigits([1.08345, 1.0835])).toBe(5);
    expect(fallbackDigits([151.204, 151.2])).toBe(3);
    expect(fallbackDigits([44210.3, 44200])).toBe(1);
  });

  it("is not fooled by float dust or over-long feed prices", () => {
    expect(fallbackDigits([0.1 + 0.2, 4293.19])).toBe(2);
    expect(fallbackDigits([4293.189453])).toBe(5);
  });

  it("falls back to the size of the price only when nothing can be read", () => {
    expect(fallbackDigits([])).toBe(2);
    expect(fallbackDigits([Number.NaN])).toBe(2);
    expect(fallbackDigits([0.1 + 0.2])).toBe(5);
    expect(fallbackDigits([4293.19 / 3])).toBe(2);
    expect(fallbackDigits([151.204 / 7])).toBe(3);
  });
});

describe("shared cross-platform chart_axis_cases.json fixture", () => {
  it("matches every symbol, step, decimals and boundary label from the shared fixture", () => {
    const fixturePath = path.resolve(__dirname, "../../../fixtures/chart_axis_cases.json");
    const data = JSON.parse(fs.readFileSync(fixturePath, "utf8")) as {
      cases: Array<{
        symbol: string;
        digits: number;
        min: number;
        max: number;
        maxLabels: number;
        expectedStep: number;
        expectedDecimals: number;
        firstText: string;
        lastText: string;
      }>;
    };
    expect(data.cases.length).toBeGreaterThan(0);
    for (const c of data.cases) {
      expect(niceStep(c.max - c.min, c.maxLabels)).toBeCloseTo(c.expectedStep, 9);
      const ticks = priceAxisTicks(c.min, c.max, c.maxLabels, c.digits);
      expect(ticks.length).toBeGreaterThan(0);
      expect(Math.max(c.digits, decimalsFor(niceStep(c.max - c.min, c.maxLabels)))).toBe(c.expectedDecimals);
      expect(ticks[0]!.text).toBe(c.firstText);
      expect(ticks[ticks.length - 1]!.text).toBe(c.lastText);
    }
  });
});
