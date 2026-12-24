import { describe, expect, it } from "vitest";

import { type BoxGrip, type ChartBox, dragBox, MIN_BOX_H, MIN_BOX_W, parseBox, VOLUME_BOX } from "./chartBox";

const W = 1000;
const H = 500;
const box: ChartBox = { x: 0.3, y: 0.3, w: 0.4, h: 0.4 };

describe("a study placed on the chart", () => {
  it("moves without changing size, and settles on an edge", () => {
    expect(dragBox(box, "move", 100, -50, W, H)).toEqual({ x: 0.4, y: 0.2, w: 0.4, h: 0.4 });
    expect(dragBox(box, "move", -290, 0, W, H).x).toBe(0);
    expect(dragBox(VOLUME_BOX, "move", 0, -205, W, H)).toEqual({ x: 0, y: 0.41, w: 1, h: 0.18 });
  });

  it("changes only the edges that are held", () => {
    expect(dragBox(box, "w", 100, 99, W, H)).toEqual({ x: 0.4, y: 0.3, w: 0.3, h: 0.4 });
    expect(dragBox(box, "se", 100, 50, W, H)).toEqual({ x: 0.3, y: 0.3, w: 0.5, h: 0.5 });
  });

  it("stays on the chart and never shrinks away, however far it is dragged", () => {
    for (const grip of ["move", "n", "s", "e", "w", "ne", "nw", "se", "sw"] as BoxGrip[])
      for (const from of [box, VOLUME_BOX])
        for (const dx of [-9999, 0, 9999])
          for (const dy of [-9999, 0, 9999]) {
            const b = dragBox(from, grip, dx, dy, W, H);
            expect(parseBox(b)).toEqual(b);
            expect(b.w * W).toBeGreaterThanOrEqual(MIN_BOX_W - 0.2);
            expect(b.h * H).toBeGreaterThanOrEqual(MIN_BOX_H - 0.2);
          }
  });

  it("refuses saved places that would not fit", () => {
    for (const bad of [null, 4, {}, { ...box, w: 0 }, { ...box, x: -0.1 }, { ...box, x: 0.8 }, { ...box, y: NaN }, { ...box, h: "1" }]) expect(parseBox(bad)).toBeNull();
  });
});
