import { describe, expect, it } from "vitest";
import { effectiveMagnetMode, nextMagnetMode, snapToBarOhlc } from "./magnet";
import type { CandleBar } from "./chart-math";

const bars: CandleBar[] = [
  { time: 100, open: 100, high: 110, low: 90, close: 105 },
  { time: 200, open: 105, high: 120, low: 95, close: 115 },
];

describe("magnet OHLC snapping", () => {
  it("cycles off -> weak -> strong -> off and supports temporary modifier toggle", () => {
    expect(nextMagnetMode("off")).toBe("weak");
    expect(nextMagnetMode("weak")).toBe("strong");
    expect(nextMagnetMode("strong")).toBe("off");

    expect(effectiveMagnetMode("off", true)).toBe("weak");
    expect(effectiveMagnetMode("weak", true)).toBe("off");
    expect(effectiveMagnetMode("strong", true)).toBe("off");
    expect(effectiveMagnetMode("strong", false)).toBe("strong");
  });

  it("snaps to nearest OHLC within weak radius and always in strong mode", () => {
    // minP=80, maxP=130, plotH=500 => 10px per price unit.
    // Bar 1 high=120 => y = 500 - ((120-80)/50)*500 = 100
    const nearHigh = snapToBarOhlc({
      x: 15,
      y: 110, // 10px away from high (100)
      bars,
      indexOfX: () => 1.2,
      minP: 80,
      maxP: 130,
      plotH: 500,
      scaleMode: "linear",
      mode: "weak",
      weakRadiusPx: 20,
    });
    expect(nearHigh.snapped).toBe(true);
    expect(nearHigh.field).toBe("high");
    expect(nearHigh.price).toBe(120);

    // Far from all OHLC: y = 450 (price 85, 100px from low 95 at y=350)
    const farWeak = snapToBarOhlc({
      x: 15,
      y: 450,
      bars,
      indexOfX: () => 1.2,
      minP: 80,
      maxP: 130,
      plotH: 500,
      scaleMode: "linear",
      mode: "weak",
      weakRadiusPx: 20,
    });
    expect(farWeak.snapped).toBe(false);
    expect(farWeak.price).toBeCloseTo(85, 5);

    const farStrong = snapToBarOhlc({
      x: 15,
      y: 450,
      bars,
      indexOfX: () => 1.2,
      minP: 80,
      maxP: 130,
      plotH: 500,
      scaleMode: "linear",
      mode: "strong",
    });
    expect(farStrong.snapped).toBe(true);
    expect(farStrong.field).toBe("low");
    expect(farStrong.price).toBe(95);
  });
});
