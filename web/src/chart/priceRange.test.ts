import { beforeEach, describe, expect, it } from "vitest";
import { DEFAULT_LIVE, readLive, writeLive } from "./liveChart";
import { firstWarning, keepWarnings, keptWarning, rangeBoxes, readRanges, stopCheckPath } from "./priceRange";

const range = (hours: number, half_50: number) => ({ symbol: "XAUUSD", timeframe: "M15", hours, price: 100, at: 1000, half_50, half_80: half_50 * 2, half_95: half_50 * 3, crosses_close: false });

describe("where price is likely to end up", () => {
  beforeEach(() => localStorage.clear());

  it("reads nothing while it is off and starts each range where the shorter one ends", () => {
    expect(readRanges({ on: false, ranges: [range(1, 1)] }).ranges).toEqual([]);
    expect(readRanges(null).on).toBe(false);
    const all = readRanges({ on: true, ranges: [range(24, 5), range(1, 1), { hours: 4 }], missing: [{ hours: 4, why: "shuts" }] });
    expect(rangeBoxes(all.ranges, 900).map((b) => [b.from, b.to, b.range.hours])).toEqual([[0, 4, 1], [4, 96, 24]]);
    expect(all.missing).toEqual([{ hours: 4, why: "shuts" }]);
  });

  it("is off, with the noisier warnings, until it is asked for", () => {
    const now = readLive({});
    expect([now.show.grid, now.show.warn_shuts, now.show.warn_stuck]).toEqual([true, true, true]);
    expect([now.show.range, now.show.warn_tiny, now.show.warn_range, now.show.warn_range_4, now.show.warn_range_24]).toEqual([false, false, false, false, false]);
    const on = { ...now, show: { ...now.show, range: true } };
    expect(writeLive({ chart_show: { later: 1 } }, now, on).chart_show).toEqual({ later: 1, range: true });
    expect(readLive({ chart_show: { range: true } }).show.range).toBe(true);
    expect(DEFAULT_LIVE.show.range).toBe(false);
  });

  it("shows a ticket the most serious warning that is not turned off", () => {
    const all = { warnings: [{ id: "stuck", text: "A" }, { id: "shuts", text: "B" }, { id: "range", text: "C" }] };
    expect(firstWarning(all, keptWarning)).toBe("A");
    keepWarnings({ ...DEFAULT_LIVE.show, warn_stuck: false });
    expect(firstWarning(all, keptWarning)).toBe("B");
    keepWarnings({ ...DEFAULT_LIVE.show, warn_stuck: false, warn_shuts: false });
    expect(firstWarning(all, keptWarning)).toBe("");
    expect(firstWarning(undefined, keptWarning)).toBe("");
    expect(stopCheckPath("XAUUSD+", 0.5)).toBe("/stop-check?symbol=XAUUSD%2B&stop=0.5");
    expect(stopCheckPath("XAUUSD", 0)).toBe("/stop-check?symbol=XAUUSD");
  });
});
