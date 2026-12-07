// @vitest-environment node
import { describe, expect, it } from "vitest";
import { Aligner, alignmentLabel, fromChartPrice, ladderToBroker, roundToTick, signedDollars, toChartPrice } from "./align";
import { buildLut, columnScale, heatIndex, heatLevel, ramp } from "./colour";
import { fixtureFrames } from "./fixture";
import type { MetaFrame } from "./frames";
import { formatSize, markWords, priceDecimals, sizeToLots, unitName, venueStatusWords } from "./words";

const meta = { pd: 2 } as const;

describe("chart alignment", () => {
  it("averages chart mid − order-flow mid and needs a few samples to trade", () => {
    const a = new Aligner(60_000, 3);
    expect(a.offset(0)).toBeNull();
    a.add(0, 84_800, 84_812.4);
    a.add(1000, 84_801, 84_813.4);
    expect(a.ready(1000)).toBe(false);
    a.add(2000, 84_799.8, 84_812.2);
    expect(a.ready(2000)).toBe(true);
    expect(a.offset(2000)).toBeCloseTo(-12.4, 6);
    // Old samples leave the window.
    expect(a.offset(70_000)).toBeNull();
    // A wrong market is refused, not averaged.
    expect(a.add(3000, 2400, 84_800)).toBe(false);
  });

  it("converts ladder prices to broker prices and back", () => {
    expect(toChartPrice(8_483_000, meta, -12.4)).toBeCloseTo(84_817.6, 6);
    expect(fromChartPrice(84_817.6, meta, -12.4)).toBe(8_483_000);
    expect(ladderToBroker(8_483_000, meta, -12.4, { tick_size: 0.01, digits: 2 })).toBe(84_817.6);
    expect(ladderToBroker(8_483_000, meta, -12.437, { tick_size: 0.5, digits: 1 })).toBe(84_817.5);
    expect(roundToTick(2401.2349, 0, 2)).toBe(2401.23);
  });

  it("words the offset with a true minus", () => {
    expect(signedDollars(-12.4)).toBe("−$12.40");
    expect(signedDollars(3.1)).toBe("+$3.10");
    expect(signedDollars(0.001)).toBe("$0.00");
    expect(alignmentLabel("Exchange data", -12.4)).toBe("Aligned to your chart: −$12.40");
    expect(alignmentLabel("COMEX gold futures order flow", -3)).toBe("COMEX gold futures order flow, aligned to spot by −$3.00");
    expect(alignmentLabel("Exchange data", null)).toMatch(/Not aligned yet/);
  });
});

describe("heat colours", () => {
  it("maps size on a log scale between lo and hi", () => {
    expect(heatLevel(5, 10, 1000)).toBe(0);
    expect(heatLevel(10, 10, 1000)).toBe(0);
    expect(heatLevel(100, 10, 1000)).toBeCloseTo(0.5, 9);
    expect(heatLevel(5000, 10, 1000)).toBe(1);
    expect(heatIndex(0, 10, 1000)).toBe(0);
    expect(heatIndex(1, 10, 1000)).toBe(1);
    expect(heatIndex(100, 10, 1000)).toBe(128);
    expect(heatIndex(1000, 10, 1000)).toBe(255);
  });

  it("runs dark blue to yellow, never through red or green", () => {
    const [r0, , b0] = ramp(0);
    const [r1, g1, b1] = ramp(1);
    expect(b0).toBeGreaterThan(r0);
    expect(r1).toBeGreaterThan(b1);
    expect(g1).toBeGreaterThan(b1);
    for (let i = 0; i <= 20; i++) {
      const [r, g, b] = ramp(i / 20);
      // Never a saturated green or red: green never far above both others.
      expect(g - Math.max(r, b)).toBeLessThan(40);
      expect(r - Math.max(g, b)).toBeLessThan(60);
    }
    const lut = buildLut(true);
    expect(lut).toHaveLength(256);
    expect(lut[0]).toBe(0);
    expect(lut[255]! >>> 24).toBe(255);
    expect(lut[255]! & 0xff).toBe(0xfe);
  });

  it("falls back to a scale from the column while the frame has none", () => {
    const recorded = fixtureFrames().find((f) => f.k === "heat");
    if (recorded?.k !== "heat") throw new Error("no heat");
    // The first seconds after a start carry no scale yet (lo = hi = 0).
    const s = columnScale({ ...recorded, lo: 0, hi: 0 }, null);
    expect(s.lo).toBeGreaterThan(0);
    expect(s.hi).toBeGreaterThan(s.lo);
    expect(columnScale({ lo: 5, hi: 50, q: [] }, null)).toEqual({ lo: 5, hi: 50 });
    expect(columnScale({ lo: 5, hi: 50, q: [] }, { lo: 1, hi: 9 })).toEqual({ lo: 1, hi: 9 });
    expect(columnScale({ lo: 0, hi: 0, q: [0, 0] }, null)).toEqual({ lo: 0.5, hi: 1 });
  });
});

describe("order-flow words", () => {
  const m: MetaFrame = { k: "meta", sym: "BTCUSD", source: "Exchange data", pd: 2, qd: 8, lot: 10000, heat_ms: 1000, bar_ms: 60000, venues: [{ id: 0, label: "Exchange 1" }, { id: 1, label: "Exchange 2" }, { id: 2, label: "Exchange 3" }] };

  it("sizes and prices", () => {
    expect(unitName("BTCUSD")).toBe("BTC");
    expect(unitName("XAUUSD")).toBe("lots");
    expect(formatSize(124_000, m)).toBe("12.4");
    expect(sizeToLots(2, m)).toBe(20_000);
    expect(sizeToLots(0.00001, m)).toBe(1);
    expect(priceDecimals(100, 2)).toBe(0);
    expect(priceDecimals(1, 2)).toBe(2);
  });

  it("says what each mark saw, in chart prices", () => {
    const pr = { meta: m, offset: 0, decimals: 0 };
    const iceberg = { k: "mark", sym: "BTCUSD", what: "iceberg", t: 0, x: -1, p: 8_483_000, q: 124_000, a: 0, r: "bid", lo: 8_483_000, hi: 8_483_000, n: 4 } as const;
    expect(markWords(iceberg, pr)).toBe("Iceberg: 12.4 BTC refilled at 84,830 (4 refills on the bid)");
    const stop = fixtureFrames().find((f) => f.k === "mark" && f.what === "stop_run");
    if (stop?.k !== "mark") throw new Error("no stop run");
    expect(markWords(stop, { ...pr, offset: -10 })).toBe("Stop run: ▼ 0.873 BTC sold through the recent low, 84,811–84,822");
  });

  it("names venues only as exchanges", () => {
    const words = venueStatusWords({ k: "status", sym: "BTCUSD", venues: [{ id: 0, state: "live", gaps: 0, basis: 0, age: 5 }, { id: 2, state: "stale", gaps: 1, basis: 0, age: 9000 }] }, m, [0, 1, 2]);
    expect(words.map((w) => w.text)).toEqual(["● Exchange 1 live", "○ Exchange 2 waiting", "▲ Exchange 3 stale"]);
  });
});
