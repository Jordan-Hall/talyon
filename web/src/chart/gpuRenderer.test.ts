import { describe, expect, it } from "vitest";
import { LineBatch, LINE_STRIDE, parseCssColor, QuadBatch, QUAD_STRIDE } from "./gpuRenderer";

describe("parseCssColor", () => {
  it("parses #rgb, #rrggbb, #rrggbbaa, rgb(), and rgba()", () => {
    const hex6 = parseCssColor("#3366ff");
    expect(hex6[0]).toBeCloseTo(0x33 / 255, 5);
    expect(hex6[1]).toBeCloseTo(0x66 / 255, 5);
    expect(hex6[2]).toBeCloseTo(1, 5);
    expect(hex6[3]).toBe(1);

    const hex3 = parseCssColor("#0f8");
    expect(hex3[0]).toBe(0);
    expect(hex3[1]).toBe(1);
    expect(hex3[2]).toBeCloseTo(0x88 / 255, 5);

    const hex8 = parseCssColor("#ffffff80");
    expect(hex8[3]).toBeCloseTo(128 / 255, 4);

    const rgba = parseCssColor("rgba(10, 20, 30, 0.25)");
    expect(rgba[0]).toBeCloseTo(10 / 255, 5);
    expect(rgba[1]).toBeCloseTo(20 / 255, 5);
    expect(rgba[2]).toBeCloseTo(30 / 255, 5);
    expect(rgba[3]).toBeCloseTo(0.25, 5);
  });
});

describe("QuadBatch & LineBatch", () => {
  it("packs 8 floats per quad, grows seamlessly, and resets without allocating", () => {
    const batch = new QuadBatch(64);
    for (let i = 0; i < 150; i++) {
      batch.pushColor(i * 4, 10, 3, 20, "#22c55e", 0.5);
    }
    expect(batch.count).toBe(150);
    const view = batch.view();
    expect(view.length).toBe(150 * QUAD_STRIDE);
    expect(view[0]).toBe(0);
    expect(view[1]).toBe(10);
    expect(view[2]).toBe(3);
    expect(view[3]).toBe(20);
    expect(view[7]).toBeCloseTo(0.5, 5);

    batch.reset();
    expect(batch.count).toBe(0);
    expect(batch.view().length).toBe(0);
  });

  it("clips quads strictly inside the plot bounds", () => {
    const batch = new QuadBatch(64);
    batch.pushClippedColor(-10, -5, 30, 25, 0, 0, 100, 100, "#ffffff");
    batch.pushClippedColor(110, 10, 20, 20, 0, 0, 100, 100, "#ffffff");
    expect(batch.count).toBe(1);
    const v = batch.view();
    expect(v[0]).toBe(0);
    expect(v[1]).toBe(0);
    expect(v[2]).toBe(20);
    expect(v[3]).toBe(20);
  });

  it("packs 9 floats per instanced anti-aliased line segment", () => {
    const lines = new LineBatch(64);
    for (let i = 0; i < 100; i++) {
      lines.pushSegment(i * 5, 100, i * 5 + 5, 95, 1.8, "#f59e0b", 0.9);
    }
    expect(lines.count).toBe(100);
    const v = lines.view();
    expect(v.length).toBe(100 * LINE_STRIDE);
    expect(v[0]).toBe(0);
    expect(v[1]).toBe(100);
    expect(v[2]).toBe(5);
    expect(v[3]).toBe(95);
    expect(v[4]).toBeCloseTo(1.8, 5);
    expect(v[8]).toBeCloseTo(0.9, 5);

    lines.reset();
    expect(lines.count).toBe(0);
  });
});
