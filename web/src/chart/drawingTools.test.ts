import { describe, expect, it } from "vitest";
import type { CandleBar, ChartDrawing } from "./chart-math";
import { anchoredVwap, drawingAt, drawTool, fibExtPrices, hitDrawing, moveDrawing, rangeProfile, type DrawingView } from "./drawingTools";

const bars: CandleBar[] = Array.from({ length: 20 }, (_, i) => ({
  time: 1000 + i * 60, open: 100 + i, high: 102 + i, low: 99 + i, close: 101 + i, volume: 10,
}));
// One pixel of height is 0.1 of price: 190 is the top, 90 is the bottom.
const view: DrawingView = {
  xOfTime: (t) => ((t - 1000) / 60) * 10, xOfIndex: (i) => i * 10, minP: 90, maxP: 190, plotW: 400, plotH: 1000,
  scaleMode: "linear", bars, fmtPrice: (p) => p.toFixed(2), withAlpha: (c) => c,
};
const at = (i: number, price: number) => ({ time: 1000 + i * 60, price });
const make = (tool: ChartDrawing["tool"], ...points: ChartDrawing["points"]): ChartDrawing => ({ id: tool, tool, points, color: "#fff" });
const yFor = (price: number) => (190 - price) * 10;

describe("drawing tools", () => {
  it("anchors VWAP at the chosen candle", () => {
    const line = anchoredVwap(bars, 1000 + 5 * 60);
    expect(line).toHaveLength(15);
    expect(line[0]?.index).toBe(5);
    expect(line[0]?.value).toBeCloseTo((107 + 104 + 106) / 3);
  });

  it("profiles only the candles in the range, whichever way it was drawn", () => {
    const p = rangeProfile(bars, 1000 + 4 * 60, 1000);
    expect([p.low, p.high]).toEqual([99, 106]);
    expect(p.volumes.reduce((a, b) => a + b, 0)).toBeCloseTo(50);
    expect(p).toEqual(rangeProfile(bars, 1000, 1000 + 4 * 60));
    expect(rangeProfile(bars, 1, 2).poc).toBe(-1);
  });

  it("extends a move from the third point", () => {
    const d = make("fib_ext", at(0, 100), at(2, 110), at(4, 105));
    expect(fibExtPrices(d).find((f) => f.ratio === 1)?.price).toBe(115);
  });

  it("finds the drawing under a press and nothing beside it", () => {
    const hray = make("hray", at(5, 140));
    expect(hitDrawing(hray, view, 300, yFor(140))).toBe(true);
    expect(hitDrawing(hray, view, 20, yFor(140))).toBe(false);
    expect(hitDrawing(make("vline", at(5, 140)), view, 52, 10)).toBe(true);
    const channel = make("channel", at(0, 140), at(10, 140), at(5, 150));
    expect(hitDrawing(channel, view, 200, yFor(150))).toBe(true);
    expect(hitDrawing(channel, view, 200, yFor(145))).toBe(false);
    const path = make("path", at(0, 140), at(5, 150), at(10, 140));
    expect(hitDrawing(path, view, 50, yFor(150))).toBe(true);
    expect(hitDrawing(path, view, 50, yFor(140))).toBe(false);
  });

  it("gives a press to the drawing on top", () => {
    const under = make("hline", at(0, 140));
    const over = make("rect", at(0, 130), at(20, 150));
    expect(drawingAt([under, over], view, 100, yFor(140))?.id).toBe("rect");
    expect(drawingAt([under, over], view, 100, yFor(100))).toBeUndefined();
  });

  it("moves every point by the same candles and price", () => {
    const d = moveDrawing(make("trend_line", at(1, 100), at(3, 110)), bars, 60, 2, (p) => p + 5);
    expect(d.points).toEqual([at(3, 105), at(5, 115)]);
    // Past the last candle it keeps the spacing instead of stopping short.
    expect(moveDrawing(make("vline", at(19, 100)), bars, 60, 3, (p) => p).points[0]).toEqual(at(22, 100));
  });

  it("comes back to where it was when moved there and back off the end", () => {
    const d = make("trend_line", at(10, 100), at(18, 110));
    const there = moveDrawing(d, bars, 60, 4, (p) => p);
    expect(moveDrawing(there, bars, 60, -4, (p) => p).points).toEqual(d.points);
  });

  it("leaves the tools the chart already draws to the chart", () => {
    expect(drawTool({} as CanvasRenderingContext2D, make("fib", at(0, 1), at(1, 2)), view)).toBe(false);
  });
});
