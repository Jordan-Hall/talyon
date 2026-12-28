import { beforeEach, describe, expect, it } from "vitest";
import { DEFAULT_LIVE, readLive, writeLive } from "./liveChart";
import { firstWarning, keepWarnings, keptWarning, rangeBoxes, readRanges, sizeAgreed, sizeCheckPath, stopCheckPath } from "./priceRange";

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
    expect([now.show.range, now.show.warn_tiny, now.show.warn_range]).toEqual([false, false, false]);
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
    expect(stopCheckPath("XAUUSD+", 0.5, 60)).toBe("/stop-check?symbol=XAUUSD%2B&stop=0.5&utc_offset_mins=60");
    expect(stopCheckPath("XAUUSD", 0, -240)).toBe("/stop-check?symbol=XAUUSD&utc_offset_mins=-240");
  });

  it("asks once more before an unusually large order, unless that is turned off", async () => {
    expect(sizeCheckPath("XAGUSD+", 30.25)).toBe("/size-check?symbol=XAGUSD%2B&lots=30.25");
    const said: string[] = [];
    const agreed = (answer: unknown, on = true, yes = false) =>
      sizeAgreed(() => (answer instanceof Error ? Promise.reject(answer) : Promise.resolve(answer)), "XAGUSD", 30.25, false, () => on, (w) => { said.push(w); return yes; });
    const odd = { question: "30.25 lots is 3,025 times your usual size on this market, 0.01 lots." };
    expect(await agreed(odd)).toBe(false);
    expect(said).toEqual([`Send 30.25 lots?\n\n${odd.question}`]);
    expect(await agreed(odd, true, true)).toBe(true);
    expect(await agreed(odd, false)).toBe(true);
    for (const none of [{ question: null }, {}, null, Object.assign(new Error("404"), { status: 404 })]) expect(await agreed(none)).toBe(true);
    expect(said).toHaveLength(2);
    localStorage.clear();
    expect(keptWarning("warn_size")).toBe(true);
  });

  it("asks before a 1-click order when the size could not be checked, and lets a reviewed one go", async () => {
    const said: string[] = [];
    const agreed = (ask: () => Promise<unknown>, atOnce: boolean) => sizeAgreed(ask, "XAGUSD", 30.25, atOnce, () => true, (w) => { said.push(w); return false; });
    const down = () => Promise.reject(new Error("no network"));
    expect([await agreed(down, false), await agreed(down, true)]).toEqual([true, false]);
    expect(said).toEqual(["Send 30.25 lots?\n\nThe size could not be checked against your usual one."]);
    // An older engine has no such check: that is an answer, and nothing is asked.
    const older = () => Promise.reject(Object.assign(new Error("not found"), { status: 404 }));
    expect(await agreed(older, true)).toBe(true);
    // Looked up before, it is not asked for again at the press.
    let asked = 0;
    const engine = () => { asked += 1; return Promise.resolve({ question: null }); };
    await agreed(engine, false);
    expect([await agreed(engine, true), asked]).toEqual([true, 1]);
  });
});
