import { describe, expect, it } from "vitest";
import { barCountdown, indexOfTime, niceTimeStep, openAt, timeAxisTicks, timeOfIndex } from "./timeAxis";

const DAY = 86_400;

describe("time axis", () => {
  it("picks a round step no finer than a bar", () => {
    expect(niceTimeStep(100, 60)).toBe(300);
    expect(niceTimeStep(100, 3600)).toBe(3600);
    expect(niceTimeStep(1e9, 60)).toBe(365 * DAY);
  });

  it("labels whole clock times and marks a new day", () => {
    const ticks = timeAxisTicks(DAY - 4000, DAY + 4000, 3600, 24);
    expect(ticks.map((t) => t.time)).toEqual([DAY - 3600, DAY, DAY + 3600]);
    expect(ticks.map((t) => t.startsDay)).toEqual([false, true, false]);
  });

  it("skips a closed market and dates the first label after it", () => {
    const times = [0, 3600, 3 * DAY, 3 * DAY + 3600];
    const ticks = timeAxisTicks(0, 3 * DAY + 3600, 3600, 24, (t) => openAt(times, 3600, t));
    expect(ticks.map((t) => t.time)).toEqual([0, 3600, 3 * DAY, 3 * DAY + 3600]);
    expect(ticks[2]!.startsDay).toBe(true);
  });

  it("maps times and bar positions both ways, past both ends", () => {
    const times = [600, 660, 720];
    for (const i of [-2, 0, 0.5, 1, 2, 5]) {
      expect(indexOfTime(times, 60, timeOfIndex(times, 60, i))).toBeCloseTo(i);
    }
  });
});

describe("bar countdown", () => {
  it("formats like the phone", () => {
    expect(barCountdown(1000, 300, 1000 + 235)).toBe("1:05");
    expect(barCountdown(0, 14_400, 14_400 - 3725)).toBe("1:02:05");
    expect(barCountdown(0, 7 * DAY, 7 * DAY - (2 * DAY + 3 * 3600))).toBe("2d 3h");
  });
  it("stays between nothing and one bar", () => {
    expect(barCountdown(0, 60, 500)).toBe("0:00");
    expect(barCountdown(100, 60, 0)).toBe("1:00");
  });
});
