import { describe, expect, it } from "vitest";
import type { Bar } from "../api/types";
import { buildPriceLadder, buildTpoProfile } from "./orderflow-calc";

const SAMPLE_BARS: Bar[] = Array.from({ length: 24 }, (_, i) => {
  const base = 3640 + Math.sin(i / 3) * 8 + i * 0.5;
  return {
    time: 1_795_800_000 + i * 900,
    open: base,
    high: base + 4.5,
    low: base - 2.0,
    close: base + (i % 3 === 0 ? -1.2 : 3.4),
  };
});

describe("orderflow-calc (TPO, price ladder)", () => {
  it("computes TPO Market Profile with VAL <= POC <= VAH", () => {
    const tpo = buildTpoProfile(SAMPLE_BARS, 1.0);
    expect(tpo).not.toBeNull();
    expect(tpo!.val).toBeLessThanOrEqual(tpo!.poc);
    expect(tpo!.poc).toBeLessThanOrEqual(tpo!.vah);
    expect(tpo!.ibHigh).toBeGreaterThan(tpo!.ibLow);
  });

  it("builds the ladder from real quotes only, with no sizes", () => {
    const rows = buildPriceLadder(3650.0, 3651.0, 0.5, 6);
    expect(rows).toHaveLength(13);
    expect(rows[0]!.price).toBeGreaterThan(rows[12]!.price);
    expect(rows.find((r) => r.bid)!.price).toBe(3650);
    expect(rows.find((r) => r.ask)!.price).toBe(3651);
    expect(Object.keys(rows[0]!).sort()).toEqual(["ask", "bid", "price"]);
    expect(buildPriceLadder(0, 0, 0.5)).toEqual([]);
  });
});
